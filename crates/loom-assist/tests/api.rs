use std::{cell::RefCell, io, path::Path};

use loom_assist::{
    Event, Provider, SYSTEM, api, external_mcp_snippet,
    keys::{self, Storage as _},
};
use serde_json::{Value, json};

#[derive(Default)]
struct FakeStore(RefCell<Option<Vec<u8>>>);

impl keys::Storage for FakeStore {
    fn read(&self, _: Provider) -> io::Result<Option<Vec<u8>>> {
        Ok(self.0.borrow().clone())
    }
    fn write(&self, _: Provider, encrypted: &[u8]) -> io::Result<()> {
        self.0.replace(Some(encrypted.into()));
        Ok(())
    }
    fn remove(&self, _: Provider) -> io::Result<()> {
        self.0.replace(None);
        Ok(())
    }
}

struct FakeProtection;
impl keys::Protection for FakeProtection {
    fn encrypt(&self, plain: &[u8]) -> io::Result<Vec<u8>> {
        Ok(plain.iter().map(|b| b ^ 0xab).collect())
    }
    fn decrypt(&self, encrypted: &[u8]) -> io::Result<Vec<u8>> {
        self.encrypt(encrypted)
    }
}

#[test]
fn key_round_trip_masks_and_rejects_bad_headers_without_overwriting() {
    let store = FakeStore::default();
    let ring = keys::Keyring::new(&store, &FakeProtection);
    let p = Provider::Claude;
    assert!(ring.load(p).unwrap().is_none());
    assert_eq!(ring.save(p, "  fake-test-1234\n").unwrap(), "••••1234");
    let encrypted = store.read(p).unwrap();
    assert_ne!(encrypted, Some(b"fake-test-1234".to_vec()));
    for key in [
        "",
        "short",
        "header\rinjection",
        "contains space",
        "non-ascii-é",
    ] {
        assert_eq!(
            ring.save(p, key).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(store.read(p).unwrap(), encrypted);
    }
    assert_eq!(ring.load(p).unwrap().unwrap().as_str(), "fake-test-1234");
    ring.remove(p).unwrap();
    ring.remove(p).unwrap();
    assert!(ring.load(p).unwrap().is_none());
}

#[test]
fn external_clients_use_normal_mcp_with_json_escaped_executable() {
    let exe = Path::new(r"C:\Program Files\loomwm\loomc.exe");
    let config: Value = serde_json::from_str(&external_mcp_snippet(exe).unwrap()).unwrap();
    assert_eq!(
        config,
        json!({"mcpServers":{"loomwm":{"command":exe,"args":["mcp"]}}})
    );
}

fn tools() -> Value {
    json!([
        {"name":"get_state","description":"State","inputSchema":{"type":"object","properties":{}}},
        {"name":"undo_last_change","description":"Undo","inputSchema":{"type":"object"}}
    ])
}

#[test]
fn provider_requests_have_only_mcp_tools_and_the_system_prompt() {
    for p in Provider::ALL {
        let request = api::Conversation::new(p, "configure", &tools())
            .unwrap()
            .request();
        let (rules, tool, schema, prompt) = match p {
            Provider::Claude => (
                &request["system"],
                &request["tools"][0],
                "input_schema",
                &request["messages"][0]["content"],
            ),
            Provider::Codex => {
                assert_eq!(request["store"], false);
                assert_eq!(request["tools"][0]["type"], "function");
                (
                    &request["instructions"],
                    &request["tools"][0],
                    "parameters",
                    &request["input"][0]["content"],
                )
            }
            Provider::Gemini => (
                &request["systemInstruction"]["parts"][0]["text"],
                &request["tools"][0]["functionDeclarations"][0],
                "parametersJsonSchema",
                &request["contents"][0]["parts"][0]["text"],
            ),
        };
        assert_eq!(rules, SYSTEM);
        assert_eq!(prompt, "configure");
        assert_eq!(tool["name"], "get_state");
        assert_eq!(tool[schema], tools()[0]["inputSchema"]);
        assert!(!request.to_string().contains("undo_last_change"));
    }
}

const ANTHROPIC: &str = "event: content_block_delta\r\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Checking\"}}\r\n\r\n";
const CLAUDE_TOOL: &str = concat!(
    "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
    // The following line comes from the same Messages SSE shape with CRLF framing.
    "event: content_block_delta\r\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Checking\"}}\r\n\r\n",
    "data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"call\",\"name\":\"get_state\",\"input\":{}}}\n\n",
    "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{}\"}}\n\n",
    "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"}}\n\n",
    "data: {\"type\":\"message_stop\"}\n\n",
);
const OPENAI_TOOL: &str = concat!(
    "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Checking\"}\n\n",
    "data: {\"type\":\"response.completed\",\"response\":{\"output\":[{\"type\":\"function_call\",\"id\":\"fc_1\",\"call_id\":\"call\",\"name\":\"get_state\",\"arguments\":\"{}\"}]}}\n\n",
);
const GEMINI_TOOL: &str = concat!(
    "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Checking\"}]}}]}\n\n",
    "data: {\"candidates\":[{\"content\":{\"parts\":[{\"functionCall\":{\"id\":\"call\",\"name\":\"get_state\",\"args\":{}},\"thoughtSignature\":\"abc\"}]},\"finishReason\":\"STOP\"}]}\n\n",
);

#[test]
fn streams_round_trip_mcp_tool_results_before_finishing() {
    for (p, tool_stream, end_stream) in [
        (
            Provider::Claude,
            CLAUDE_TOOL,
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\ndata: {\"type\":\"message_stop\"}\n\n",
        ),
        (
            Provider::Codex,
            OPENAI_TOOL,
            "data: {\"type\":\"response.completed\",\"response\":{\"output\":[]}}\n\n",
        ),
        (
            Provider::Gemini,
            GEMINI_TOOL,
            "data: {\"candidates\":[{\"finishReason\":\"STOP\"}]}\n\n",
        ),
    ] {
        let mut requests = Vec::new();
        let mut events = Vec::new();
        let mut run_tool = |name: &str, args: Value| {
            assert_eq!(name, "get_state");
            assert_eq!(args, json!({}));
            Ok(json!({"state":"ok"}))
        };
        api::Conversation::new(p, "state?", &tools())
            .unwrap()
            .run(
                |request| {
                    requests.push(request);
                    Ok(io::Cursor::new(if requests.len() == 1 {
                        tool_stream
                    } else {
                        end_stream
                    }))
                },
                &mut run_tool,
                &mut |event| events.push(event),
            )
            .unwrap();
        assert_eq!(
            events,
            vec![
                Event::Text("Checking".into()),
                Event::ToolCall {
                    id: "call".into(),
                    name: "get_state".into(),
                    arguments: json!({})
                },
                Event::ToolResult {
                    id: "call".into(),
                    result: json!({"state":"ok"}),
                    failed: false
                },
                Event::Done
            ]
        );
        let retry = &requests[1];
        match p {
            Provider::Claude => assert_eq!(
                retry["messages"][2]["content"][0],
                json!({"type":"tool_result","tool_use_id":"call","content":"{\"state\":\"ok\"}","is_error":false})
            ),
            Provider::Codex => assert_eq!(
                retry["input"][2],
                json!({"type":"function_call_output","call_id":"call","output":"{\"state\":\"ok\"}"})
            ),
            Provider::Gemini => {
                assert_eq!(retry["contents"][1]["parts"][1]["thoughtSignature"], "abc");
                assert_eq!(
                    retry["contents"][2]["parts"][0]["functionResponse"],
                    json!({"id":"call","name":"get_state","response":{"state":"ok"}})
                );
            }
        }
        assert_eq!(requests.len(), 2);
    }
}

#[test]
fn unknown_tools_are_never_dispatched_and_truncated_streams_do_not_finish() {
    for stream in [
        OPENAI_TOOL.replace("get_state", "undo_last_change"),
        ANTHROPIC.into(),
    ] {
        let mut events = Vec::new();
        let blocked = stream.contains("undo_last_change");
        let mut attempts = 0;
        let result = api::Conversation::new(
            if blocked {
                Provider::Codex
            } else {
                Provider::Claude
            },
            "test",
            &tools(),
        )
        .unwrap()
        .run(
            |_| {
                attempts += 1;
                Ok(io::Cursor::new(if attempts == 1 {
                    stream.as_str()
                } else {
                    ""
                }))
            },
            &mut |_, _| panic!("a disallowed call reached MCP"),
            &mut |event| events.push(event),
        );
        assert!(result.is_err());
        assert!(!events.contains(&Event::Done));
        assert!(!events.iter().any(|e| matches!(e, Event::ToolCall { .. })));
    }
}
