# loom-assist

The Settings Assistant runs the provider's official Windows CLI with the provider's own sign-in. It sends one turn over stdin and normalizes JSONL events from stdout. A temporary session directory holds the MCP and policy configuration, not auth tokens. Windows uses a sibling `loomc.exe`; it does not search for an arbitrary `loomc` on `PATH`.

- **Claude Code:** [`--tools ""`, `--strict-mcp-config`, `--allowedTools`, `--permission-mode dontAsk`, and streaming flags](https://code.claude.com/docs/en/cli-reference). Do not use `--bare`: it does not use Claude subscription sign-in. Status and sign-in use `claude auth status` and `claude auth login`.
- **Gemini CLI:** [headless JSONL](https://geminicli.com/docs/cli/headless/) and an [admin-tier deny-by-default tool policy](https://geminicli.com/docs/reference/policy-engine/) with only the preview MCP server allowed. The Assistant refuses to replace managed Gemini settings. Sign in with Google in the official interactive console. A successful turn confirms sign-in without reading credential files.
- **Codex CLI:** `codex login` and `codex login status` are available in Settings. Chat stays disabled: disabling shell and web does not establish that the model-specific `apply_patch` tool and other built-ins are disabled.

The provider receives only a preview MCP connection. Settings does not trust a provider-reported diff or token: it independently previews the proposed tool arguments on a separate local connection. The approved token binds a config change to the previewed before/after content, or a Logitech change to the session's opaque, stale-checked plan.

Real Windows checks: verify OAuth login and headless tool discovery on each active CLI; confirm shell/file/web tools are unavailable and an explicit write attempt only returns a diff. Test Caps Lock as Ctrl, generic mouse side buttons, a Logitech assignment and restart, a discarded proposal, and Undo. Confirm the npm launcher paths and Settings motion/scroll behavior on the target PC.
