use std::{io, path::Path};

use serde_json::{Value, json};

pub mod api;
pub mod keys;
mod stream;
pub use stream::{Event, Stream};
#[cfg(windows)]
pub mod windows;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Provider {
    #[default]
    Claude,
    Codex,
    Gemini,
}

pub const TOOLS: &[&str] = &[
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
];

pub const SYSTEM: &str = include_str!("../prompts/system.md");
pub const GEMINI_POLICY: &str = include_str!("../prompts/gemini-policy.toml");
pub const CODEX_PENDING: &str = "Chat coming soon: tool restriction not verifiable yet.";

pub trait Cli {
    fn status(&self, provider: Provider) -> Status;
    fn sign_in(&self, provider: Provider) -> io::Result<()>;
    fn chat(&self, provider: Provider, prompt: &str, emit: &mut dyn FnMut(Event))
    -> io::Result<()>;
}

#[derive(Clone, Debug)]
pub enum Status {
    Missing,
    Installed {
        version: String,
        signed_in: Option<bool>,
    },
}

impl Provider {
    pub const ALL: [Self; 3] = [Self::Claude, Self::Codex, Self::Gemini];

    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex (ChatGPT)",
            Self::Gemini => "Gemini",
        }
    }

    pub fn binary(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Gemini => "gemini",
        }
    }

    pub fn install(self) -> &'static str {
        match self {
            Self::Claude => "winget install Anthropic.ClaudeCode",
            Self::Codex => "npm install -g @openai/codex",
            Self::Gemini => "npm install -g @google/gemini-cli",
        }
    }

    pub fn login(self) -> &'static [&'static str] {
        match self {
            Self::Claude => &["auth", "login"],
            Self::Codex => &["login"],
            Self::Gemini => &[],
        }
    }

    pub fn command(self, session: &Path) -> Result<Vec<String>, &'static str> {
        let config = session.join("settings.json").to_string_lossy().into_owned();
        let strings = |args: &[&str]| {
            args.iter()
                .map(|arg| (*arg).into())
                .collect::<Vec<String>>()
        };
        match self {
            Self::Claude => {
                let allowed = TOOLS
                    .iter()
                    .map(|name| format!("mcp__loomwm__{name}"))
                    .collect::<Vec<_>>()
                    .join(",");
                let mut args = strings(&[
                    "-p",
                    "--output-format",
                    "stream-json",
                    "--verbose",
                    "--include-partial-messages",
                    "--tools",
                    "",
                    "--permission-mode",
                    "dontAsk",
                    "--strict-mcp-config",
                    "--setting-sources",
                    "",
                    "--disable-slash-commands",
                    "--no-session-persistence",
                    "--settings",
                    r#"{"disableAllHooks":true,"autoMemoryEnabled":false}"#,
                    "--mcp-config",
                    &config,
                    "--allowedTools",
                    &allowed,
                    "--system-prompt",
                    SYSTEM,
                ]);
                args.push("--".into());
                Ok(args)
            }
            Self::Gemini => {
                let policy = session.join("policy.toml").to_string_lossy().into_owned();
                Ok(strings(&[
                    "--output-format",
                    "stream-json",
                    "--extensions",
                    "none",
                    "--allowed-mcp-server-names",
                    "loomwm",
                    "--admin-policy",
                    &policy,
                    "-p",
                    "Follow the loomwm instructions and answer the request from stdin.",
                ]))
            }
            Self::Codex => Err(CODEX_PENDING),
        }
    }
}

fn mcp_config(loomc: &Path, args: &[&str]) -> Value {
    json!({"mcpServers":{"loomwm":{"command":loomc, "args":args}}})
}

pub fn external_mcp_snippet(loomc: &Path) -> serde_json::Result<String> {
    serde_json::to_string_pretty(&mcp_config(loomc, &["mcp"]))
}

pub fn mcp_settings(provider: Provider, loomc: &Path) -> Value {
    let mut settings = mcp_config(loomc, &["mcp", "--preview-only"]);
    if provider == Provider::Gemini {
        settings["mcp"] = json!({"allowed":["loomwm"]});
        settings["tools"] = json!({"core":[]});
        settings["hooksConfig"] = json!({"enabled":false});
        settings["security"] =
            json!({"auth":{"selectedType":"oauth-personal","enforcedType":"oauth-personal"}});
        settings["privacy"] = json!({"usageStatisticsEnabled":false});
    }
    settings
}

pub fn prompt(
    provider: Provider,
    config: &Value,
    devices: &Value,
    history: &[(bool, String)],
    request: &str,
) -> String {
    let context = json!({"current_config_summary":config,"connected_devices":devices});
    let messages = history.iter().rev().take(8).collect::<Vec<_>>().into_iter().rev()
        .map(|(user, message)| json!({"role":if *user {"user"} else {"assistant"}, "message":message}))
        .collect::<Vec<_>>();
    let rules = if provider == Provider::Gemini {
        SYSTEM
    } else {
        ""
    };
    format!(
        "{rules}\nRead-only context (JSON): {context}\nPrevious messages (JSON): {}\nCurrent user request: {}",
        json!(messages),
        json!(request)
    )
}
