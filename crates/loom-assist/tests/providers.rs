use std::path::Path;

use loom_assist::{CODEX_PENDING, Event, Provider, Stream, mcp_settings, prompt};
use serde_json::json;

fn arg<'a>(args: &'a [String], option: &str) -> &'a str {
    &args[args.iter().position(|arg| arg == option).unwrap() + 1]
}

#[test]
fn providers_are_fail_closed_and_use_read_only_mcp() {
    let root = Path::new("session fixture");
    let claude = Provider::Claude.command(root).unwrap();
    let gemini = Provider::Gemini.command(root).unwrap();
    assert!(claude.iter().any(|arg| arg == "--strict-mcp-config"));
    assert!(claude.iter().any(|arg| arg == "--include-partial-messages"));
    assert!(!claude.iter().any(|arg| arg == "--bare"));
    assert_eq!(arg(&claude, "--tools"), "");
    assert_eq!(arg(&claude, "--permission-mode"), "dontAsk");
    assert_eq!(
        arg(&claude, "--mcp-config"),
        root.join("settings.json").to_str().unwrap()
    );
    assert!(
        arg(&claude, "--allowedTools")
            .split(',')
            .all(|tool| tool.starts_with("mcp__loomwm__") && !tool.contains('*'))
    );
    assert_eq!(
        arg(&gemini, "--admin-policy"),
        root.join("policy.toml").to_str().unwrap()
    );
    assert_eq!(arg(&gemini, "--extensions"), "none");
    assert_eq!(arg(&gemini, "--allowed-mcp-server-names"), "loomwm");
    for (provider, args) in [(Provider::Claude, claude), (Provider::Gemini, gemini)] {
        assert_eq!(arg(&args, "--output-format"), "stream-json");
        let exe = Path::new(r"C:\Program Files\loomwm\loomc.exe");
        let settings = mcp_settings(provider, exe);
        assert_eq!(
            settings["mcpServers"],
            json!({"loomwm":{"command":exe,"args":["mcp","--preview-only"]}})
        );
        if provider == Provider::Gemini {
            assert_eq!(settings["mcp"]["allowed"], json!(["loomwm"]));
            assert_eq!(settings["tools"]["core"], json!([]));
        }
    }
    assert_eq!(Provider::Codex.command(root), Err(CODEX_PENDING));
}

#[test]
fn context_is_encoded_as_data_and_rules_are_supplied_to_both_providers() {
    let input = prompt(
        Provider::Gemini,
        &json!({"bar":"light"}),
        &json!(["mouse"]),
        &[(false, "earlier\ntext".into())],
        "¿Qué puedo cambiar?",
    );
    assert!(input.starts_with(loom_assist::SYSTEM));
    for value in [
        r#""bar":"light""#,
        r#""connected_devices":["mouse"]"#,
        r#""role":"assistant""#,
        r#"earlier\ntext"#,
        "¿Qué puedo cambiar?",
    ] {
        assert!(input.contains(value), "{value}");
    }
    assert!(
        arg(
            &Provider::Claude.command(Path::new("session")).unwrap(),
            "--system-prompt"
        )
        .contains("Never apply or undo")
    );
}

#[test]
fn official_stream_shapes_normalize_text_calls_results_and_terminal_events() {
    let claude = [
        r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hola"}}}"#,
        r##"{"type":"assistant","message":{"content":[{"type":"text","text":"Hola"},{"type":"tool_use","id":"call","name":"mcp__loomwm__set_appearance","input":{"accent":"#123456"}}]}}"##,
        r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"call","content":"diff"}]}}"#,
        r#"{"type":"result","subtype":"success","is_error":false}"#,
    ];
    let gemini = [
        r#"{"type":"message","role":"assistant","content":"Hola","delta":true}"#,
        r##"{"type":"tool_use","tool_id":"call","tool_name":"mcp_loomwm_set_appearance","parameters":{"accent":"#123456"}}"##,
        r#"{"type":"tool_result","tool_id":"call","status":"success","output":"diff"}"#,
        r#"{"type":"result","status":"success"}"#,
    ];
    for (provider, lines) in [(Provider::Claude, claude), (Provider::Gemini, gemini)] {
        let mut parser = Stream::new(provider);
        let events: Vec<_> = lines
            .iter()
            .flat_map(|line| parser.line(line).unwrap())
            .collect();
        assert_eq!(
            events,
            vec![
                Event::Text("Hola".into()),
                Event::ToolCall {
                    id: "call".into(),
                    name: "set_appearance".into(),
                    arguments: json!({"accent":"#123456"})
                },
                Event::ToolResult {
                    id: "call".into(),
                    result: json!("diff"),
                    failed: false
                },
                Event::Done
            ]
        );
        assert!(matches!(
            parser.line("not JSON").unwrap().as_slice(),
            [Event::Warning(_)]
        ));
        assert!(matches!(
            parser.line(r#"{"type":"error"}"#).unwrap().as_slice(),
            [Event::Error(_)]
        ));
    }
}

#[test]
fn terminal_provider_failures_and_tool_errors_are_distinct() {
    for (provider, tool, end, expected) in [
        (
            Provider::Claude,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"call","content":"unavailable","is_error":true}]}}"#,
            r#"{"type":"result","subtype":"error_during_execution","is_error":true}"#,
            "Claude Code could not complete the request.",
        ),
        (
            Provider::Gemini,
            r#"{"type":"tool_result","tool_id":"call","output":"unavailable","status":"error"}"#,
            r#"{"type":"result","status":"error"}"#,
            "Gemini CLI could not complete the request. Check its sign-in.",
        ),
    ] {
        let mut parser = Stream::new(provider);
        assert_eq!(
            parser.line(tool).unwrap(),
            [Event::ToolResult {
                id: "call".into(),
                result: json!("unavailable"),
                failed: true
            }]
        );
        assert_eq!(
            parser.line(end).unwrap(),
            [Event::Error(expected.into()), Event::Done]
        );
    }
}

#[test]
fn claude_message_start_resets_delta_dedup_and_malformed_line_does_not_reset_it() {
    let mut parser = Stream::new(Provider::Claude);
    let start = r#"{"type":"stream_event","event":{"type":"message_start"}}"#;
    let delta = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"hi"}}}"#;
    let full = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"hi"}]}}"#;
    assert!(parser.line(start).unwrap().is_empty());
    assert_eq!(parser.line(delta).unwrap(), [Event::Text("hi".into())]);
    assert_eq!(
        parser.line("{bad json").unwrap(),
        [Event::Warning(
            "Skipped a malformed provider stream event.".into()
        )]
    );
    assert!(parser.line(full).unwrap().is_empty());
    assert!(parser.line(start).unwrap().is_empty());
    assert_eq!(parser.line(full).unwrap(), [Event::Text("hi".into())]);
}

#[test]
fn context_retains_the_last_eight_history_messages_in_order() {
    let history = (0..10)
        .map(|i| (i % 2 == 0, format!("message {i}")))
        .collect::<Vec<_>>();
    let rendered = prompt(Provider::Claude, &json!({}), &json!([]), &history, "prompt");
    let line = rendered
        .lines()
        .find_map(|line| line.strip_prefix("Previous messages (JSON): "))
        .unwrap();
    let messages: serde_json::Value = serde_json::from_str(line).unwrap();
    let expected = (2..10).map(|i| json!({"role": if i % 2 == 0 { "user" } else { "assistant" }, "message": format!("message {i}")})).collect::<Vec<_>>();
    assert_eq!(messages, json!(expected));
}
