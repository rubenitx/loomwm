//! Line-delimited JSON-RPC for the local MCP stdio transport.

mod logitech;
mod store;
mod tools;

use std::{
    io::{self, BufRead, Read, Write},
    path::Path,
};

use serde_json::{Value, json};

const MAX_FRAME: u64 = 1024 * 1024;
const VERSION: &str = "2025-11-25";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadPhase {
    Check,
    Reload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    External,
    PreviewOnly,
    Approval,
}

/// Serve one MCP client until EOF. Only protocol messages are written to `output`.
pub fn serve(
    mut input: impl BufRead,
    output: &mut impl Write,
    path: Option<&Path>,
    mode: Mode,
    mut state: impl FnMut() -> Result<Value, String>,
    mut reload: impl FnMut(&Path, ReloadPhase) -> Result<(), String>,
) -> io::Result<()> {
    let mut line = Vec::new();
    let mut logitech = logitech::Session::default();
    loop {
        line.clear();
        if input
            .by_ref()
            .take(MAX_FRAME)
            .read_until(b'\n', &mut line)?
            == 0
        {
            return Ok(());
        }
        let response = if line.len() as u64 == MAX_FRAME && !line.ends_with(b"\n") {
            input.skip_until(b'\n')?;
            Some(rpc_error(Value::Null, -32700, "Request line too long"))
        } else {
            match serde_json::from_slice::<Value>(&line) {
                Ok(request) => {
                    dispatch(request, path, mode, &mut logitech, &mut state, &mut reload)
                }
                Err(_) => Some(rpc_error(Value::Null, -32700, "Parse error")),
            }
        };
        if let Some(response) = response {
            serde_json::to_writer(&mut *output, &response)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
}

fn dispatch(
    request: Value,
    path: Option<&Path>,
    mode: Mode,
    logitech: &mut logitech::Session,
    state: &mut impl FnMut() -> Result<Value, String>,
    reload: &mut impl FnMut(&Path, ReloadPhase) -> Result<(), String>,
) -> Option<Value> {
    let id = request.get("id");
    let method = request["method"].as_str();
    if request["jsonrpc"] != "2.0"
        || method.is_none()
        || id.is_some_and(|id| !(id.is_string() || id.is_number() || id.is_null()))
    {
        return Some(rpc_error(Value::Null, -32600, "Invalid Request"));
    }
    let id = id?.clone(); // Notifications never invoke tools or receive a response.
    let params = &request["params"];
    if request.get("params").is_some() && !params.is_object() {
        return Some(rpc_error(id, -32602, "Invalid params"));
    }
    let result = match method? {
        "initialize" => {
            let Some(requested) = params["protocolVersion"].as_str() else {
                return Some(rpc_error(id, -32602, "Invalid params"));
            };
            let version = match requested {
                "2024-11-05" | "2025-03-26" | "2025-06-18" | VERSION => requested,
                _ => VERSION,
            };
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "loomwm", "version": env!("CARGO_PKG_VERSION")},
                "instructions": if mode == Mode::PreviewOnly {
                    "This server can only preview changes. Show the proposed diff; Settings applies or undoes after approval."
                } else {
                    "Preview every change, show the diff to the user, and only then apply after approval. Keep the undo_token."
                }
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools::definitions()}),
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return Some(rpc_error(id, -32602, "Invalid params"));
            };
            let empty = json!({});
            let args = params.get("arguments").unwrap_or(&empty);
            let (body, is_error) =
                match tools::call(name, args, path, mode, logitech, state, reload) {
                    Ok(value) => (value.to_string(), false),
                    Err(error) => (error, true),
                };
            json!({"isError": is_error, "content": [{"type": "text", "text": body}]})
        }
        _ => return Some(rpc_error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

fn rpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

#[cfg(test)]
mod tests;
