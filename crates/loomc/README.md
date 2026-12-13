# loomc

`loomc` controls the running loomwm daemon on Windows:

- `loomc focus left` sends a command and prints nothing on success.
- `loomc state` prints a pretty-printed JSON state response.
- `loomc subscribe` prints the current state and then one JSON line per change.
- `loomc mcp [--preview-only]` serves the loomwm and Logitech tools over MCP stdio.
- `loomc --help` prints usage; `loomc --version` prints the client version.

Exit codes: **0** success, **1** daemon or I/O error, **2** incorrect usage,
**3** daemon not running. On other platforms, the executable reports that it
only runs on Windows and exits with **1**.

## Protocol

Connect to the local named pipe `\\.\pipe\loomwm` as the user running the
daemon. Send one UTF-8 JSON object per line. A command such as
`{"command":"focus left"}` receives `{"ok":true}` after the WM thread processes
it. `exec` commands are refused over the pipe (they only run from keybindings).
This acknowledges the command, not the success of any external program or
Win32 side effect. Errors use `{"ok":false,"error":"..."}`.

`{"query":"state"}` receives `{"ok":true,"state":<Snapshot>,"windows":{...}}`;
`windows` maps window IDs to `title` and `process_path`.
`{"subscribe":true}` uses the same response shape for the current snapshot and
each subsequent change, including changes to window metadata. A subscriber
that cannot keep up can be disconnected. The MCP client also queries
`{"query":"config-path"}` to verify that the daemon is running against the config
it is about to edit.

## MCP stdio server

Configure your MCP client to launch the installed `loomc.exe` with argument `mcp`.
The server exchanges one UTF-8 JSON-RPC message per line; it writes only protocol
responses to stdout. No authentication or extra service is required for this
local stdio transport. The server exposes settings, not general file or shell access.

- `get_config`, `get_state`, `list_input_devices`: read TOML sections, the running
  window manager's state, or a Windows input inventory with friendly names for
  mice, keyboards, and touchpads. Each device has a representative raw interface
  `id`, a primary `kind` and all reported `kinds`, an `internal` marker when
  identifiable, and `vid`, `pid`, and `vendor` when known. Collections of the
  same physical device are grouped when Windows supplies enough information.
- `list_shortcuts`, `set_shortcut`, `remove_shortcut`: inspect or edit chords.
  A conflicting shortcut is refused unless you explicitly pass `replace: true`.
- `list_key_remaps`, `set_key_remap`, `remove_key_remap`: inspect or edit physical
  key mappings. Example: `{"from":"capslock","tap":"escape","hold":"ctrl"}`.
- `set_appearance`, `set_bar_modules`, `set_layout`: change colors, borders,
  ordered bar zones, or layout defaults and gaps.
- `list_mouse_buttons`, `set_mouse_button`: inspect or remap side buttons, middle
  click and horizontal tilt on any mouse. Example: `{"button":"x1","key":"ctrl+tab"}`.
- `undo_last_change`: preview or undo the latest write using its `undo_token`.
- `list_logitech_devices`: list known Logi Options+ devices and assignable controls.
- `plan_logitech_change`: preview an assignment using the device ID, profile,
  slot and optional gesture arm. Omit `arm` for buttons without a gesture arm.
  Keystrokes use the supported USB HID codes listed in the tool schema, with
  distinct modifier usages in the range 224–231.
- `apply_logitech_change`: use the returned `plan_token` in the same MCP session;
  set `dry_run: false` only after approval. A successful write makes a backup and
  restarts Options+. `undo_logitech_change` uses that session's `undo_token` to
  reverse the affected assignment only, and refuses if it has changed since apply.
  If a commit fails, its token stays valid for retry; the assignment is checked again.

`loomc mcp --preview-only` forces all write and undo requests to remain previews,
even with `dry_run: false`. Settings' Assistant uses this mode for model requests
and independently builds the preview it shows before accepting Apply or Undo.

Writes default to `dry_run: true`. Show the returned diff to the user before
repeating the request with `dry_run: false`. Equivalent mappings and color
spellings (for example `ctrl` and `lctrl` in a key remap) return `No changes.`
without rewriting the file, creating a backup, or reloading the daemon.
Real writes require the daemon to be
using the standard `%APPDATA%\loomwm\config.toml`, keep the five most recent
backups alongside it, and request a live reload. If a reload fails after saving,
the response still provides the diff and undo token, with a `reload_error`. Undo
also makes a backup, and refuses to overwrite subsequent edits. Avoid editing the
same configuration concurrently in Settings or a text editor. MCP replaces the
config atomically and reports the retained backup path if a failed save leaves
the config state uncertain. The adjacent `config.toml.loomc.lock` file records
the latest writer's PID and acquisition time (Unix seconds). Leave it in place:
the OS releases the actual lock when that writer exits, even after a crash.
An old record does not block writes, and an active lock does not expire.
