//! Provider wire formats. The transport and the local preview-only MCP session are injected.
use std::{
    collections::BTreeMap,
    io::{self, BufRead},
};

use serde_json::{Value, json};

use crate::{Event, Provider, SYSTEM, TOOLS};

const MAX_FRAME: u64 = 1024 * 1024;
const MAX_CALLS: usize = 32;

pub struct Conversation {
    provider: Provider,
    tools: Vec<Value>,
    messages: Vec<Value>,
}

impl Conversation {
    pub fn new(provider: Provider, prompt: &str, definitions: &Value) -> io::Result<Self> {
        let tools = array(definitions)?
            .iter()
            .filter(|tool| {
                tool["name"]
                    .as_str()
                    .is_some_and(|name| TOOLS.contains(&name))
                    && tool["inputSchema"].is_object()
                    && tool["description"].is_string()
            })
            .cloned()
            .collect::<Vec<_>>();
        if tools.is_empty() {
            return Err(io::Error::other("No loomwm preview tools available"));
        }
        let message = if provider == Provider::Gemini {
            json!({"role":"user","parts":[{"text":prompt}]})
        } else {
            json!({"role":"user","content":prompt})
        };
        Ok(Self {
            provider,
            tools,
            messages: vec![message],
        })
    }

    pub fn request(&self) -> Value {
        let declarations = self
            .tools
            .iter()
            .map(|tool| {
                let mut declaration =
                    json!({"name":tool["name"],"description":tool["description"]});
                match self.provider {
                    Provider::Claude => declaration["input_schema"] = tool["inputSchema"].clone(),
                    Provider::Codex => {
                        declaration["type"] = json!("function");
                        declaration["parameters"] = tool["inputSchema"].clone();
                        declaration["strict"] = json!(false);
                    }
                    Provider::Gemini => {
                        declaration["parametersJsonSchema"] = tool["inputSchema"].clone()
                    }
                }
                declaration
            })
            .collect::<Vec<_>>();
        match self.provider {
            Provider::Claude => {
                json!({"model":"claude-sonnet-4-6","system":SYSTEM,"messages":self.messages,"tools":declarations,"max_tokens":4096,"stream":true})
            }
            Provider::Codex => {
                json!({"model":"gpt-4.1-mini","instructions":SYSTEM,"input":self.messages,"tools":declarations,"max_output_tokens":4096,"stream":true,"store":false})
            }
            Provider::Gemini => {
                json!({"systemInstruction":{"parts":[{"text":SYSTEM}]},"contents":self.messages,"tools":[{"functionDeclarations":declarations}],"generationConfig":{"maxOutputTokens":8192}})
            }
        }
    }

    pub fn run<R: BufRead>(
        mut self,
        mut send: impl FnMut(Value) -> io::Result<R>,
        tool: &mut dyn FnMut(&str, Value) -> io::Result<Value>,
        emit: &mut dyn FnMut(Event),
    ) -> io::Result<()> {
        let mut count = 0;
        for _ in 0..8 {
            let turn = Turn::read(self.provider, send(self.request())?, emit)?;
            if turn.calls.is_empty() {
                emit(Event::Done);
                return Ok(());
            }
            count += turn.calls.len();
            if count > MAX_CALLS {
                return Err(io::Error::other("Assistant tool call limit reached"));
            }
            // Validate the entire batch before letting any call reach the subprocess.
            if turn.calls.iter().any(|call| {
                !self
                    .tools
                    .iter()
                    .any(|definition| definition["name"] == call.name)
            }) {
                return Err(io::Error::other(
                    "Provider requested a tool outside the loomwm preview tools",
                ));
            }
            let results = turn.calls.iter().map(|call| {
                emit(Event::ToolCall {id:call.id.clone(), name:call.name.clone(), arguments:call.args.clone()});
                let (result, failed) = match tool(&call.name, call.args.clone()) {
                    Ok(result) => (result, false),
                    Err(error) => (json!({"error":error.to_string()}), true),
                };
                emit(Event::ToolResult {id:call.id.clone(), result: result.clone(), failed});
                match self.provider {
                    Provider::Claude => json!({"type":"tool_result","tool_use_id":call.id,"content":result.to_string(),"is_error":failed}),
                    Provider::Codex => json!({"type":"function_call_output","call_id":call.id,"output":result.to_string()}),
                    Provider::Gemini => {
                        let response = if result.is_object() {result} else {json!({"result":result})};
                        let mut part = json!({"functionResponse":{"name":call.name,"response":response}});
                        if let Some(id) = &call.gemini_id { part["functionResponse"]["id"] = json!(id); }
                        part
                    }
                }
            }).collect::<Vec<_>>();
            match self.provider {
                Provider::Claude => self.messages.extend([
                    json!({"role":"assistant","content":turn.output}),
                    json!({"role":"user","content":results}),
                ]),
                Provider::Codex => {
                    self.messages.extend(turn.output);
                    self.messages.extend(results);
                }
                Provider::Gemini => self.messages.extend([
                    json!({"role":"model","parts":turn.output}),
                    json!({"role":"user","parts":results}),
                ]),
            }
        }
        Err(io::Error::other("Assistant tool turn limit reached"))
    }
}

struct Call {
    id: String,
    name: String,
    args: Value,
    gemini_id: Option<String>,
}

struct Turn {
    calls: Vec<Call>,
    output: Vec<Value>,
}

#[derive(Default)]
struct Parser {
    blocks: BTreeMap<u64, (Value, String)>,
    output: Vec<Value>,
    reason: Option<String>,
}

impl Turn {
    fn read(
        provider: Provider,
        mut reader: impl BufRead,
        emit: &mut dyn FnMut(Event),
    ) -> io::Result<Self> {
        let mut parser = Parser::default();
        let mut data = String::new();
        let mut line = String::new();
        let mut finished = false;
        // Bound both individual SSE frames and the amount of output replayed to a provider.
        let mut total = 0;
        loop {
            line.clear();
            let bytes = std::io::Read::take(reader.by_ref(), MAX_FRAME + 1).read_line(&mut line)?;
            total += bytes;
            if total > 4 * MAX_FRAME as usize || bytes as u64 > MAX_FRAME {
                return Err(io::Error::other("Provider stream exceeded its size limit"));
            }
            let line = line.trim_end_matches(['\r', '\n']);
            if let Some(part) = line.strip_prefix("data:") {
                if !data.is_empty() {
                    data.push('\n');
                }
                data.push_str(part.strip_prefix(' ').unwrap_or(part));
            } else if line.is_empty() && !data.is_empty() {
                if data != "[DONE]" {
                    match serde_json::from_str::<Value>(&data) {
                        Ok(msg) => finished = parser.event(provider, msg, emit)?,
                        Err(_) => emit(Event::Warning(
                            "Skipped a malformed provider stream event.".into(),
                        )),
                    }
                }
                data.clear();
            }
            if finished || bytes == 0 {
                break;
            }
        }
        if !finished {
            return Err(io::Error::other(
                "Provider stream ended before the turn completed",
            ));
        }
        let mut calls = Vec::new();
        let mut output = parser.output;
        if provider == Provider::Claude {
            for (mut block, args) in parser.blocks.into_values() {
                if block["type"] == "tool_use" && !args.is_empty() {
                    block["input"] = serde_json::from_str(&args).map_err(|_| invalid())?;
                }
                output.push(block);
            }
        }
        for part in &output {
            let (id, name, args, gemini_id) = match provider {
                Provider::Claude if part["type"] == "tool_use" => (
                    text(&part["id"])?.into(),
                    text(&part["name"])?,
                    part["input"].clone(),
                    None,
                ),
                Provider::Codex if part["type"] == "function_call" => (
                    text(&part["call_id"])?.into(),
                    text(&part["name"])?,
                    serde_json::from_str(text(&part["arguments"])?).map_err(|_| invalid())?,
                    None,
                ),
                Provider::Gemini if part["functionCall"].is_object() => {
                    let f = &part["functionCall"];
                    let id = f["id"].as_str().map(str::to_owned);
                    let args = f.get("args").cloned().unwrap_or_else(|| json!({}));
                    (
                        id.clone()
                            .unwrap_or_else(|| format!("gemini-{}", calls.len())),
                        text(&f["name"])?,
                        args,
                        id,
                    )
                }
                _ => continue,
            };
            if !args.is_object() {
                return Err(invalid());
            }
            calls.push(Call {
                id,
                name: name.into(),
                args,
                gemini_id,
            });
        }
        if provider == Provider::Claude
            && (parser.reason.as_deref() == Some("tool_use")) == calls.is_empty()
        {
            return Err(invalid());
        }
        Ok(Self { calls, output })
    }
}

impl Parser {
    fn event(
        &mut self,
        provider: Provider,
        msg: Value,
        emit: &mut dyn FnMut(Event),
    ) -> io::Result<bool> {
        let kind = msg["type"].as_str().unwrap_or_default();
        if msg.get("error").is_some()
            || matches!(kind, "error" | "response.failed" | "response.incomplete")
        {
            return Err(io::Error::other(
                "Provider could not complete the API request",
            ));
        }
        match (provider, kind) {
            (Provider::Claude, "content_block_start") => {
                let index = msg["index"].as_u64().ok_or_else(invalid)?;
                let block = msg["content_block"].clone();
                emit_text(&block["text"], emit);
                self.blocks.insert(index, (block, String::new()));
            }
            (Provider::Claude, "content_block_delta") => {
                let index = msg["index"].as_u64().ok_or_else(invalid)?;
                let (block, args) = self.blocks.get_mut(&index).ok_or_else(invalid)?;
                let delta = &msg["delta"];
                match delta["type"].as_str() {
                    Some("text_delta") => {
                        let chunk = text(&delta["text"])?;
                        block["text"] = json!(format!("{}{chunk}", text(&block["text"])?));
                        emit_text(&delta["text"], emit);
                    }
                    Some("input_json_delta") => args.push_str(text(&delta["partial_json"])?),
                    _ => {}
                }
            }
            (Provider::Claude, "message_delta") => {
                self.reason = msg["delta"]["stop_reason"].as_str().map(str::to_owned)
            }
            (Provider::Claude, "message_stop") => {
                if !matches!(
                    self.reason.as_deref(),
                    Some("end_turn" | "stop_sequence" | "tool_use")
                ) {
                    return Err(io::Error::other("Anthropic did not finish its response"));
                }
                return Ok(true);
            }
            (Provider::Codex, "response.output_text.delta" | "response.refusal.delta") => {
                emit_text(&msg["delta"], emit)
            }
            (Provider::Codex, "response.completed") => {
                self.output = array(&msg["response"]["output"])?.clone();
                return Ok(true);
            }
            (Provider::Gemini, _) => {
                if msg["promptFeedback"]["blockReason"].is_string() {
                    return Err(io::Error::other("Gemini blocked the API request"));
                }
                let candidate = &msg["candidates"][0];
                if let Some(parts) = candidate["content"]["parts"].as_array() {
                    for part in parts {
                        if part["thought"] != true {
                            emit_text(&part["text"], emit);
                        }
                    }
                    self.output.extend_from_slice(parts);
                }
                match candidate["finishReason"].as_str() {
                    Some("STOP") => return Ok(true),
                    Some(_) => return Err(io::Error::other("Gemini did not finish its response")),
                    None => {}
                }
            }
            _ => {}
        }
        Ok(false)
    }
}

fn text(value: &Value) -> io::Result<&str> {
    value.as_str().ok_or_else(invalid)
}
fn array(value: &Value) -> io::Result<&Vec<Value>> {
    value.as_array().ok_or_else(invalid)
}
fn invalid() -> io::Error {
    io::Error::other("Invalid provider stream or tool data")
}
fn emit_text(value: &Value, emit: &mut dyn FnMut(Event)) {
    if let Some(text) = value.as_str().filter(|text| !text.is_empty()) {
        emit(Event::Text(text.into()));
    }
}
