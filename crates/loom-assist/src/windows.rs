use std::{
    env, fs,
    io::{self, BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

use serde_json::{Value, json};

use crate::{Cli, Event, GEMINI_POLICY, Provider, Status, Stream, mcp_settings};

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

fn sibling() -> io::Result<PathBuf> {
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
        let mut cmd =
            official(provider).ok_or_else(|| io::Error::other("Official CLI not installed"))?;
        let session = tempfile::tempdir()?;
        let home = session.path();
        let args = provider.command(home).map_err(io::Error::other)?;
        let config = mcp_settings(provider, &sibling()?);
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
                .stderr(Stdio::null())
                .spawn()?,
        );
        let mut stdin = child
            .0
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("missing CLI stdin"))?;
        stdin.write_all(prompt.as_bytes())?;
        drop(stdin);
        let stdout = child
            .0
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("missing CLI stdout"))?;
        let mut stream = Stream::new(provider);
        let mut done = false;
        for line in BufReader::new(stdout).lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            // Some provider versions print human startup notices on stdout.
            if !line.trim_start().starts_with('{') {
                continue;
            }
            for event in stream.line(&line)? {
                if event == Event::Done {
                    done = true;
                } else {
                    emit(event);
                }
            }
        }
        if !child.0.wait()?.success() || !done {
            return Err(io::Error::other(
                "The provider ended the session. Check its sign-in and version.",
            ));
        }
        emit(Event::Done);
        Ok(())
    }
}

/// Private stdio connection. Its handles are never passed to the provider process.
pub struct Approval {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    _child: Process,
}

impl Approval {
    pub fn open() -> io::Result<Self> {
        let mut child = Process(
            Command::new(sibling()?)
                .args(["mcp", "--settings-approval"])
                .creation_flags(NO_WINDOW)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?,
        );
        let input = child
            .0
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("missing loomc stdin"))?;
        let stdout = child
            .0
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("missing loomc stdout"))?;
        Ok(Self {
            input,
            output: BufReader::new(stdout),
            _child: child,
        })
    }

    pub fn call(&mut self, name: &str, args: Value) -> io::Result<Value> {
        serde_json::to_writer(
            &mut self.input,
            &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}),
        )?;
        self.input.write_all(b"\n")?;
        self.input.flush()?;
        let mut line = String::new();
        self.output.read_line(&mut line)?;
        let response: Value = serde_json::from_str(&line)?;
        decode_tool(&response["result"])
    }

    pub fn context(&mut self) -> (Value, Value) {
        let mut current = json!({});
        for section in ["layout", "bar", "border", "input"] {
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
