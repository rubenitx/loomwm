use std::{
    env, fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{Cli, Event, GEMINI_POLICY, Provider, Status, Stream, api, keys::Key, mcp_settings};

mod credentials;
mod http;
pub use credentials::{Dpapi, EncryptedFiles};

const IDLE: Duration = Duration::from_secs(60);
const RPC_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_LINE: u64 = 1024 * 1024;

#[derive(Clone, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    fn check(&self) -> io::Result<()> {
        if self.0.load(Ordering::Relaxed) {
            Err(io::Error::other("Assistant response stopped."))
        } else {
            Ok(())
        }
    }
}

fn receive<T>(
    receiver: &mpsc::Receiver<T>,
    stop: &Stop,
    deadline: Instant,
    timeout: &str,
) -> io::Result<Option<T>> {
    loop {
        stop.check()?;
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, timeout));
        }
        match receiver.recv_timeout(remaining.min(Duration::from_millis(100))) {
            Ok(value) => return Ok(Some(value)),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

fn read_line(reader: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut line = Vec::new();
    let count = reader.take(MAX_LINE + 1).read_until(b'\n', &mut line)?;
    if count as u64 > MAX_LINE {
        return Err(io::Error::other(
            "Assistant subprocess response exceeded its size limit",
        ));
    }
    Ok((count != 0).then(|| String::from_utf8_lossy(&line).into_owned()))
}

const NO_WINDOW: u32 = 0x0800_0000;
const NEW_CONSOLE: u32 = 0x0000_0010;

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn find(executable: &str) -> Option<PathBuf> {
    let mut paths: Vec<_> = env::var_os("PATH")
        .iter()
        .flat_map(env::split_paths)
        .collect();
    paths.extend(env::var_os("APPDATA").map(|root| PathBuf::from(root).join("npm")));
    paths.extend(env::var_os("USERPROFILE").map(|root| PathBuf::from(root).join(".local/bin")));
    paths.extend(
        env::var_os("LOCALAPPDATA").map(|root| PathBuf::from(root).join("Microsoft/WinGet/Links")),
    );
    paths
        .into_iter()
        .filter(|path| path.is_absolute())
        .map(|path| path.join(executable))
        .find(|file| file.is_file())
}

fn official(provider: Provider) -> Option<Command> {
    if let Some(exe) = find(&format!("{}.exe", provider.binary())) {
        return Some(Command::new(exe));
    }
    let shim = find(&format!("{}.cmd", provider.binary()))?;
    let script = shim.parent()?.join(match provider {
        Provider::Claude => "node_modules/@anthropic-ai/claude-code/cli.js",
        Provider::Codex => "node_modules/@openai/codex/bin/codex.js",
        Provider::Gemini => "node_modules/@google/gemini-cli/dist/index.js",
    });
    if !script.is_file() {
        return None;
    }
    let mut node = Command::new(find("node.exe")?);
    node.arg(script);
    Some(node)
}

fn subscription(command: &mut Command) -> &mut Command {
    for key in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_VERTEX",
        "CLAUDE_CODE_USE_FOUNDRY",
        "CLAUDE_CODE_SIMPLE",
        "OPENAI_API_KEY",
        "CODEX_API_KEY",
        "GEMINI_API_KEY",
        "GOOGLE_API_KEY",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "GOOGLE_GENAI_USE_VERTEXAI",
        "GOOGLE_GENAI_USE_GCA",
        "NODE_OPTIONS",
    ] {
        command.env_remove(key);
    }
    command
}

pub fn loomc_path() -> io::Result<PathBuf> {
    let path = env::current_exe()?.with_file_name("loomc.exe");
    path.is_file()
        .then_some(path)
        .ok_or_else(|| io::Error::other("loomc.exe is missing from the loomwm installation"))
}

#[derive(Clone, Copy, Default)]
pub struct WindowsCli;

impl Cli for WindowsCli {
    fn status(&self, provider: Provider) -> Status {
        let Some(mut cmd) = official(provider) else {
            return Status::Missing;
        };
        let version = subscription(&mut cmd)
            .arg("--version")
            .creation_flags(NO_WINDOW)
            .stdin(Stdio::null())
            .output()
            .ok()
            .filter(|out| out.status.success())
            .and_then(|out| {
                String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .last()
                    .map(|line| line.chars().take(80).collect())
            })
            .unwrap_or_else(|| "Version unavailable".into());
        let signed_in = official(provider).and_then(|mut cmd| {
            let args = match provider {
                Provider::Claude => &["auth", "status"][..],
                Provider::Codex => &["login", "status"],
                Provider::Gemini => return None,
            };
            let out = subscription(&mut cmd)
                .args(args)
                .creation_flags(NO_WINDOW)
                .stdin(Stdio::null())
                .output()
                .ok()?;
            match provider {
                Provider::Claude => {
                    serde_json::from_slice::<Value>(&out.stdout).ok()?["loggedIn"].as_bool()
                }
                Provider::Codex if out.status.success() => Some(true),
                Provider::Codex if out.status.code() == Some(1) => Some(false),
                _ => None,
            }
        });
        Status::Installed { version, signed_in }
    }

    fn sign_in(&self, provider: Provider) -> io::Result<()> {
        let mut cmd =
            official(provider).ok_or_else(|| io::Error::other("Official CLI not installed"))?;
        // Reap the visible CLI only after it exits. Its own terminal handles OAuth.
        let mut child = subscription(&mut cmd)
            .args(provider.login())
            .creation_flags(NEW_CONSOLE)
            .spawn()?;
        let _ = child.wait()?;
        Ok(())
    }

    fn chat(
        &self,
        provider: Provider,
        prompt: &str,
        emit: &mut dyn FnMut(Event),
    ) -> io::Result<()> {
        self.chat_until(provider, prompt, &Stop::default(), emit)
    }
}

impl WindowsCli {
    pub fn chat_until(
        &self,
        provider: Provider,
        prompt: &str,
        stop: &Stop,
        emit: &mut dyn FnMut(Event),
    ) -> io::Result<()> {
        stop.check()?;
        let mut cmd =
            official(provider).ok_or_else(|| io::Error::other("Official CLI not installed"))?;
        let session = tempfile::tempdir()?;
        let home = session.path();
        let args = provider.command(home).map_err(io::Error::other)?;
        let config = mcp_settings(provider, &loomc_path()?);
        fs::write(home.join("settings.json"), config.to_string())?;
        if provider == Provider::Gemini {
            let managed = [
                "GEMINI_CLI_SYSTEM_SETTINGS_PATH",
                "GEMINI_CLI_SYSTEM_DEFAULTS_PATH",
                "GEMINI_CLI_SYSTEM_POLICIES_PATH",
            ]
            .iter()
            .any(|key| env::var_os(key).is_some())
                || env::var_os("ProgramData")
                    .is_some_and(|root| PathBuf::from(root).join("gemini-cli").exists());
            if managed {
                return Err(io::Error::other(
                    "Gemini chat cannot replace an administrator's CLI settings.",
                ));
            }
            // App-owned settings; OAuth remains with the CLI in its usual profile.
            cmd.env(
                "GEMINI_CLI_SYSTEM_SETTINGS_PATH",
                home.join("settings.json"),
            );
            fs::write(home.join("policy.toml"), GEMINI_POLICY)?;
        }
        let mut child = Process(
            subscription(&mut cmd)
                .args(args)
                .current_dir(home)
                .creation_flags(NO_WINDOW)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?,
        );
        let mut stdin = child
            .0
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("missing CLI stdin"))?;
        let stdout = child
            .0
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("missing CLI stdout"))?;
        let mut stderr = child
            .0
            .stderr
            .take()
            .ok_or_else(|| io::Error::other("missing CLI stderr"))?;
        let prompt = prompt.as_bytes().to_vec();
        let (send, lines) = mpsc::sync_channel(16);
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let result = (|| {
                stdin.write_all(&prompt)?;
                drop(stdin);
                while let Some(line) = read_line(&mut reader)? {
                    if send.send(Ok(line)).is_err() {
                        break;
                    }
                }
                Ok::<_, io::Error>(())
            })();
            if let Err(error) = result {
                let _ = send.send(Err(error));
            }
        });
        let tail = Arc::new(Mutex::new(Vec::new()));
        let tail_writer = tail.clone();
        let (stderr_done, stderr_closed) = mpsc::channel();
        thread::spawn(move || {
            let mut bytes = [0; 1024];
            while let Ok(count @ 1..) = stderr.read(&mut bytes) {
                let mut tail = tail_writer.lock().unwrap();
                tail.extend_from_slice(&bytes[..count]);
                let surplus = tail.len().saturating_sub(2048);
                tail.drain(..surplus);
            }
            let _ = stderr_done.send(());
        });
        let result = (|| {
            let mut stream = Stream::new(provider);
            let mut done = false;
            let mut failure = None;
            let mut deadline = Instant::now() + IDLE;
            while let Some(line) = receive(
                &lines,
                stop,
                deadline,
                "Provider stopped sending output (60 seconds).",
            )? {
                let line = line?;
                deadline = Instant::now() + IDLE;
                // Some provider versions print human startup notices on stdout; only JSON
                // objects are stream events, so a malformed one is the only warning case.
                if !line.trim_start().starts_with('{') {
                    continue;
                }
                for event in stream.line(&line)? {
                    match event {
                        Event::Done => done = true,
                        Event::Error(error) => failure = Some(error),
                        other => emit(other),
                    }
                }
            }
            loop {
                stop.check()?;
                if let Some(status) = child.0.try_wait()? {
                    if let Some(error) = failure {
                        return Err(io::Error::other(error));
                    }
                    if !status.success() || !done {
                        return Err(io::Error::other(
                            "The provider ended the session. Check its sign-in and version.",
                        ));
                    }
                    return Ok(());
                }
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "Provider did not exit after its response.",
                    ));
                }
                thread::sleep(Duration::from_millis(50));
            }
        })();
        drop(child);
        if let Err(error) = result {
            let _ = stderr_closed.recv_timeout(Duration::from_millis(200));
            let tail = tail.lock().unwrap();
            let text = String::from_utf8_lossy(&tail)
                .chars()
                .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
                .collect::<String>();
            let message = if text.trim().is_empty() {
                error.to_string()
            } else {
                format!("{error}\nProvider stderr (tail): {}", text.trim())
            };
            emit(Event::Error(message.clone()));
            return Err(io::Error::new(error.kind(), message));
        }
        emit(Event::Done);
        Ok(())
    }
}

pub fn api_chat(
    provider: Provider,
    key: &Key,
    prompt: &str,
    stop: &Stop,
    emit: &mut dyn FnMut(Event),
) -> io::Result<()> {
    let mut mcp = Approval::connect("--preview-only", stop.clone())?;
    mcp.rpc("initialize", json!({"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"loomwm","version":env!("CARGO_PKG_VERSION")}}))?;
    mcp.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))?;
    let tools = mcp.rpc("tools/list", json!({}))?;
    api::Conversation::new(provider, prompt, &tools["tools"])?.run(
        |body| http::post(provider, key, body, stop),
        &mut |name, args| mcp.call(name, args),
        emit,
    )
}

/// Private stdio connection. Its handles are never passed to the provider process.
pub struct Approval {
    input: mpsc::Sender<Value>,
    output: mpsc::Receiver<io::Result<Value>>,
    child: Option<Process>,
    stop: Stop,
    next_id: u64,
}

impl Approval {
    pub fn open() -> io::Result<Self> {
        Self::open_until(Stop::default())
    }

    pub fn open_until(stop: Stop) -> io::Result<Self> {
        Self::connect("--settings-approval", stop)
    }

    /// Hand a preview session to the user-controlled Apply/Undo UI.
    pub fn for_user(mut self) -> Self {
        self.stop = Stop::default();
        self
    }

    fn connect(mode: &str, stop: Stop) -> io::Result<Self> {
        stop.check()?;
        let mut child = Process(
            Command::new(loomc_path()?)
                .args(["mcp", mode])
                .creation_flags(NO_WINDOW)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?,
        );
        let mut stdin = child
            .0
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("missing loomc stdin"))?;
        let stdout = child
            .0
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("missing loomc stdout"))?;
        let (input, requests) = mpsc::channel::<Value>();
        let (responses, output) = mpsc::channel();
        thread::spawn(move || {
            let mut stdout = BufReader::new(stdout);
            for request in requests {
                let result = (|| {
                    serde_json::to_writer(&mut stdin, &request)?;
                    stdin.write_all(b"\n")?;
                    stdin.flush()?;
                    if request.get("id").is_none() {
                        return Ok(None);
                    }
                    let line = read_line(&mut stdout)?.ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            "loomc exited before returning a tool response",
                        )
                    })?;
                    serde_json::from_str(&line)
                        .map(Some)
                        .map_err(|_| io::Error::other("loomc returned malformed JSON-RPC"))
                })();
                match result {
                    Ok(None) => {}
                    Ok(Some(value)) => {
                        if responses.send(Ok(value)).is_err() {
                            break;
                        }
                    }
                    Err(error) => {
                        let _ = responses.send(Err(error));
                        break;
                    }
                }
            }
        });
        Ok(Self {
            input,
            output,
            child: Some(child),
            stop,
            next_id: 1,
        })
    }

    fn send(&self, request: Value) -> io::Result<()> {
        self.stop.check()?;
        if self.child.is_none() {
            return Err(io::Error::other("loomc tool session is closed"));
        }
        self.input
            .send(request)
            .map_err(|_| io::Error::other("loomc tool session exited"))
    }

    fn rpc(&mut self, method: &str, params: Value) -> io::Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let result = (|| {
            self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
            let response = receive(
                &self.output,
                &self.stop,
                Instant::now() + RPC_TIMEOUT,
                "loomc did not reply within 45 seconds",
            )?
            .ok_or_else(|| io::Error::other("loomc exited before returning a tool response"))??;
            if response["jsonrpc"] != "2.0" || response["id"] != id {
                return Err(io::Error::other(
                    "loomc returned an unexpected JSON-RPC response id",
                ));
            }
            if let Some(error) = response.get("error") {
                let message = error["message"]
                    .as_str()
                    .unwrap_or("Unknown JSON-RPC error");
                return Err(io::Error::other(format!(
                    "loomc RPC {method} failed ({}): {message}",
                    error["code"]
                )));
            }
            response
                .get("result")
                .cloned()
                .ok_or_else(|| io::Error::other("loomc response had no JSON-RPC result"))
        })();
        if result.is_err() {
            self.child.take();
        }
        result
    }

    pub fn call(&mut self, name: &str, args: Value) -> io::Result<Value> {
        decode_tool(&self.rpc("tools/call", json!({"name":name,"arguments":args}))?)
    }

    pub fn context(&mut self) -> (Value, Value) {
        let mut current = json!({});
        for section in ["layout", "bar", "border", "input"] {
            if self.child.is_none() {
                break;
            }
            if let Ok(value) = self.call("get_config", json!({"section":section})) {
                current[section] = value["sections"][section].clone();
            }
        }
        let devices = self
            .call("list_input_devices", json!({}))
            .unwrap_or(Value::Null);
        let logitech = self
            .call("list_logitech_devices", json!({}))
            .unwrap_or(Value::Null);
        (current, json!({"windows":devices,"logitech":logitech}))
    }
}

fn decode_tool(reply: &Value) -> io::Result<Value> {
    let text = reply["content"][0]["text"]
        .as_str()
        .ok_or_else(|| io::Error::other("Invalid loomc response"))?;
    if reply["isError"] == true {
        return Err(io::Error::other(text.to_owned()));
    }
    Ok(serde_json::from_str(text)?)
}
