# loomc

`loomc` controls the running loomwm daemon on Windows:

- `loomc focus left` sends a command and prints nothing on success.
- `loomc state` prints a pretty-printed JSON state response.
- `loomc subscribe` prints the current state and then one JSON line per change.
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
that cannot keep up can be disconnected.
