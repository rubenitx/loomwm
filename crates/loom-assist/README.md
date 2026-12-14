# loom-assist

The Settings Assistant can use the provider's official Windows CLI with its own sign-in, or send streaming HTTPS requests using the user's API key. Both routes use a sibling `loomc.exe`; the assistant does not search for an arbitrary `loomc` on `PATH`.

The CLI route sends one turn over stdin and normalizes JSONL events from stdout. A temporary session directory holds the MCP and policy configuration, not auth tokens. **Stop** ends an active turn. CLI failures show a bounded stderr tail in Settings.

- **Claude Code:** [`--tools ""`, `--strict-mcp-config`, `--allowedTools`, `--permission-mode dontAsk`, and streaming flags](https://code.claude.com/docs/en/cli-reference). Do not use `--bare`: it does not use Claude subscription sign-in. Status and sign-in use `claude auth status` and `claude auth login`.
- **Gemini CLI:** [headless JSONL](https://geminicli.com/docs/cli/headless/) and an [admin-tier deny-by-default tool policy](https://geminicli.com/docs/reference/policy-engine/) with only the preview MCP server allowed. The Assistant refuses to replace managed Gemini settings. Sign in with Google in the official interactive console. A successful turn confirms sign-in without reading credential files.
- **Codex CLI:** `codex login` and `codex login status` are available in Settings. Chat stays disabled: disabling shell and web does not establish that the model-specific `apply_patch` tool and other built-ins are disabled.

The API route uses Anthropic Messages, OpenAI Responses, or Gemini `streamGenerateContent` through WinHTTP. Keys are encrypted with Windows DPAPI for the current user, stored separately from `config.toml`, and used only in HTTPS request headers. Tools come from `loomc mcp --preview-only`; the assistant exposes only its approved loomwm tools using those schemas and dispatches calls back over stdio. Other AI apps can copy a normal `loomc mcp` configuration from Settings instead.

The provider receives only a preview MCP connection. Settings does not trust a provider-reported diff or token: it independently previews the proposed tool arguments on a separate local connection. The approved token binds a config change to the previewed before/after content, or a Logitech change to the session's opaque, stale-checked plan.

Real Windows checks: verify OAuth login and headless tool discovery on each active CLI; confirm shell/file/web tools are unavailable and an explicit write attempt only returns a diff. Test Caps Lock as Ctrl, generic mouse side buttons, a Logitech assignment and restart, a discarded proposal, and Undo. Confirm the npm launcher paths and Settings motion/scroll behavior on the target PC.
