use serde_json::Value;

use crate::Provider;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Text(String),
    ToolCall {
        id: String,
        name: String,
        arguments: Value,
    },
    ToolResult {
        id: String,
        result: Value,
        failed: bool,
    },
    Error(String),
    Warning(String),
    Done,
}

pub struct Stream {
    provider: Provider,
    claude_deltas: bool,
}

impl Stream {
    pub fn new(provider: Provider) -> Self {
        Self {
            provider,
            claude_deltas: false,
        }
    }

    pub fn line(&mut self, line: &str) -> serde_json::Result<Vec<Event>> {
        let msg: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(_) => {
                return Ok(vec![Event::Warning(
                    "Skipped a malformed provider stream event.".into(),
                )]);
            }
        };
        let mut events = Vec::new();
        let kind = msg["type"].as_str().unwrap_or_default();
        match (self.provider, kind) {
            (Provider::Claude, "stream_event") => {
                let event = &msg["event"];
                if event["type"] == "message_start" {
                    self.claude_deltas = false;
                }
                if event["type"] == "content_block_delta"
                    && event["delta"]["type"] == "text_delta"
                    && let Some(text) = event["delta"]["text"].as_str()
                {
                    events.push(Event::Text(text.into()));
                    self.claude_deltas = true;
                }
            }
            (Provider::Claude, "assistant" | "user") => {
                if let Some(content) = msg["message"]["content"].as_array() {
                    for block in content {
                        match block["type"].as_str() {
                            Some("text") if kind == "assistant" && !self.claude_deltas => {
                                if let Some(text) = block["text"].as_str() {
                                    events.push(Event::Text(text.into()));
                                }
                            }
                            Some("tool_use") if kind == "assistant" => {
                                call(&mut events, &block["id"], &block["name"], &block["input"])
                            }
                            Some("tool_result") if kind == "user" => result(
                                &mut events,
                                &block["tool_use_id"],
                                &block["content"],
                                block["is_error"] == true,
                            ),
                            _ => {}
                        }
                    }
                }
            }
            (Provider::Claude, "result") => {
                if msg["is_error"] == true || msg["subtype"] != "success" {
                    events.push(Event::Error(
                        "Claude Code could not complete the request.".into(),
                    ));
                }
                events.push(Event::Done);
            }
            (Provider::Gemini, "message") if msg["role"] == "assistant" => {
                if let Some(text) = msg["content"].as_str() {
                    events.push(Event::Text(text.into()));
                }
            }
            (Provider::Gemini, "tool_use") => call(
                &mut events,
                &msg["tool_id"],
                &msg["tool_name"],
                &msg["parameters"],
            ),
            (Provider::Gemini, "tool_result") => result(
                &mut events,
                &msg["tool_id"],
                &msg["output"],
                msg["status"] == "error",
            ),
            (Provider::Gemini, "result") => {
                if msg["status"] != "success" {
                    events.push(Event::Error(
                        "Gemini CLI could not complete the request. Check its sign-in.".into(),
                    ));
                }
                events.push(Event::Done);
            }
            (Provider::Codex, "item.completed") => {
                let item = &msg["item"];
                match item["type"].as_str() {
                    Some("agent_message") => {
                        if let Some(text) = item["text"].as_str() {
                            events.push(Event::Text(text.into()));
                        }
                    }
                    Some("mcp_tool_call") => result(
                        &mut events,
                        &item["id"],
                        &item["result"],
                        item["status"] == "failed",
                    ),
                    _ => {}
                }
            }
            (Provider::Codex, "item.started") if msg["item"]["type"] == "mcp_tool_call" => {
                let item = &msg["item"];
                call(&mut events, &item["id"], &item["tool"], &item["arguments"]);
            }
            (Provider::Codex, "turn.completed") => events.push(Event::Done),
            (_, "error" | "turn.failed") => events.push(Event::Error(
                "The provider reported an error. Check its sign-in and version.".into(),
            )),
            _ => {}
        }
        Ok(events)
    }
}

fn call(events: &mut Vec<Event>, id: &Value, name: &Value, args: &Value) {
    if let (Some(id), Some(name)) = (id.as_str(), name.as_str())
        && args.is_object()
    {
        let name = name
            .strip_prefix("mcp__loomwm__")
            .or_else(|| name.strip_prefix("mcp_loomwm_"))
            .unwrap_or(name);
        events.push(Event::ToolCall {
            id: id.into(),
            name: name.into(),
            arguments: args.clone(),
        });
    }
}

fn result(events: &mut Vec<Event>, id: &Value, value: &Value, failed: bool) {
    if let Some(id) = id.as_str() {
        events.push(Event::ToolResult {
            id: id.into(),
            result: value.clone(),
            failed,
        });
    }
}
