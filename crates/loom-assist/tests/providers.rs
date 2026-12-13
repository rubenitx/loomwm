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
        assert!(parser.line("not JSON").is_err());
        assert!(matches!(
            parser.line(r#"{"type":"error"}"#).unwrap().as_slice(),
            [Event::Error(_)]
        ));
    }
}
