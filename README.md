<p align="center">
  <img src="assets/logo.png" width="128" alt="loomwm logo">
</p>

<h1 align="center">loomwm</h1>

<p align="center">
  <strong>A scrolling tiling window manager for Windows, with a GPU-rendered workspace bar.</strong><br>
  The niri / OmniWM way of working, native on Windows. Written in Rust with GPUI.
</p>

---

loomwm puts your windows in **columns on an infinite horizontal strip**. Your monitor is a
viewport that scrolls over the strip, so opening a window never squeezes the others: it just
adds a column to the right. Workspaces, a modern workspace bar with real application icons,
keyboard-first control and a CLI come in one tool, instead of stitching a tiler, a bar and
AutoHotkey together.

> **Status: pre-alpha.** Usable for testing. Expect rough edges and breaking config changes.
> loomwm always puts every window back on screen when it exits (quit hotkey, Ctrl+C, closing
> its console, logoff or a crash).

## Features

- **Scrolling columns** (niri style): column width presets ⅓ · ½ · ⅔, full-width and
  fullscreen toggles, centring, stacking windows inside a column, moving columns around.
- **Dwindle**: a binary split tree that fills the workspace instead of scrolling.
- **Smooth layout transitions**: visible windows ease into their new positions and sizes.
- **Workspaces per monitor**: workspaces 1–9 are distributed round-robin across connected
  monitors (primary first, then left to right). Switch back and forth, cycle over workspaces,
  or move windows between them. Hidden workspaces are parked off-screen, so taskbar and
  Alt+Tab keep working (selecting a parked window brings its workspace back).
- **Workspace bar** rendered with GPUI on the GPU: floating islands with the focused window,
  one chip per workspace with the **icons of its applications**, and a clock in your Windows
  locale. Click a chip to switch, or click an icon to focus that window.
  It reserves its space like the taskbar: maximized windows stop below it.
- **Floating windows**: toggle a window out of the tiled layout without losing workspace
  membership. Floating windows return to their last position when their workspace reopens.
- **Scratchpads**: park up to ten windows and summon them centred on the current workspace.
- **Quake terminal**: launch a configured terminal on demand and toggle it as an always-on-top
  drop-down on the focused monitor.
- **Focus border** in the accent colour on the active window (Windows 11). Optional
  **inactive-window dimming** keeps the foreground window undimmed.
- **Keyboard and mouse layer**: double-tap modifier triggers, key and mouse button remapping, and wheel inversion.
- **Insights and What's new**: private, local activity charts with a Markdown report export,
  and the changelog shown once after every update.
- **Welcome tour and settings window**: a skippable first-run tour (practice the shortcuts, pick
  your accent and keys) and a settings app that edits `config.toml` live, comments intact.
- **TOML config** (reload with `Alt+Shift+R`), OmniWM-style default shortcuts and window rules.
- **IPC + `loomc`**: drive everything from scripts, or subscribe to state changes as JSON.

## Install

Download and extract the Windows x64 zip from [Releases](https://github.com/rubenitx/loomwm/releases)
(or use the `loomwm-windows-x64` artifact from the latest
[CI run](https://github.com/rubenitx/loomwm/actions/workflows/ci.yml)). In PowerShell, from the extracted folder, run:

```powershell
.\loomwm.exe install | Out-Host
```

This copies `loomwm.exe` and its sibling `loomc.exe` (if present) to `%LOCALAPPDATA%\Programs\loomwm`,
creates a Start Menu shortcut that Windows Search and Raycast can find, and enables autostart for
that installation, preserving any `--config` path from the previous registration. The installer
prints the registered command. Use `install --no-autostart` to leave the sign-in registration unchanged.
To update, run `install` from the new extracted folder, then restart loomwm. If the update fails,
the installer reports which steps completed. Close any running loomwm or loomc processes and retry
if Windows prevents replacing a binary.

To build and install from source:

```powershell
git clone https://github.com/rubenitx/loomwm
cd loomwm
cargo build --release          # needs Rust (MSVC) and the Windows SDK
.\target\release\loomwm.exe install | Out-Host
```

To uninstall, run `loomwm.exe uninstall | Out-Host` (use the full path if needed). This disables autostart and
removes the Start Menu shortcut without touching your configuration or Insights data. Quit loomwm
with `loomc quit` or <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>E</kbd>, then delete
`%LOCALAPPDATA%\Programs\loomwm` manually after the uninstall command exits.

Launching `loomwm.exe` again while it runs (Start menu, Raycast, Win+R) opens its settings.

Run `loomwm --dry-run` to preview the default layout on the primary monitor without moving anything.

| Flag | Meaning |
| --- | --- |
| `--config <path>` | Config file (default `%APPDATA%\loomwm\config.toml`, created on first run). |
| `--no-bar` | Run the window manager without the workspace bar. |
| `--dry-run` | Print the one-shot layout plan and exit. |
| `--version`, `--help` | Version and usage. |

Logs go to `%LOCALAPPDATA%\loomwm\loomwm.log`.

To start loomwm when you sign in to Windows, run `loomwm autostart enable` (or
`loomwm autostart enable --config "C:\My Config\config.toml"`). Use `loomwm autostart status`
to check the current user's registration and `loomwm autostart disable` to remove it.
Only `autostart enable` accepts `--config`.

## Default shortcuts

`Alt` plays the role of OmniWM's Option key. Every binding can be changed in the config.

| Keys | Action |
| --- | --- |
| `Alt+1…9` | Switch to workspace N |
| `Alt+Shift+1…9` | Move the focused window to workspace N |
| `Alt+←/→/↑/↓` | Focus left / right / up / down |
| `Alt+Shift+←/→/↑/↓` | Move within or between Niri columns, or swap Dwindle tiles |
| `Alt+Home` / `Alt+End` | Focus the first / last column |
| `Ctrl+Alt+1…9` | Focus column N |
| `Ctrl+Alt+Shift+←/→` | Move the column left / right |
| `Ctrl+Alt+Home` / `Ctrl+Alt+End` | Move the column to the start / end |
| `Alt+.` / `Alt+,` | Cycle column width through the presets |
| `Alt+-` / `Alt+=` | Shrink / grow the focused column or tile by 5 percentage points |
| `Alt+Shift+F` | Toggle full-width column |
| `Alt+Enter` | Toggle fullscreen |
| `Alt+Shift+L` | Toggle the focused workspace between Niri and Dwindle |
| `Alt+Shift+Space` | Toggle the focused window between floating and tiled |
| `Alt+Shift+B` | Balance column widths |
| `Alt+C` | Centre the focused column |
| `Ctrl+Alt+Z` | Back to the previous workspace |
| `Ctrl+Alt+Shift+↑/↓` | Move the window to the previous / next workspace |
| `Ctrl+Win+Tab` | Focus the next monitor |
| `Ctrl+Alt+Space` | Toggle the command palette |
| `Alt+Shift+O` | Toggle the workspace Overview |
| `Alt+Backquote` / `Alt+Shift+Backquote` | Cycle forward / backward through recent windows |
| `Ctrl+Alt+Backquote` | Toggle the Quake terminal (when configured) |
| Unbound | Show/hide a scratchpad or assign the focused window to a slot |
| `Alt+Shift+Q` | Close the focused window |
| `Alt+Shift+R` | Reload the config |
| `Alt+Shift+E` | Quit loomwm (windows are restored) |

The palette searches windows across all workspaces and lists commands with their configured
shortcuts. Type to filter, use the arrows or Tab / Shift+Tab to select, and press Enter to
activate the result. Esc or switching away closes the palette. If you have an existing
`[keybindings]` table, add `"ctrl+alt+space" = "toggle-palette"` to enable the shortcut.

Overview shows the focused monitor’s workspaces with live window previews where Windows
supports them and app icons otherwise. Type to filter by title or app, use arrows or
Tab / Shift+Tab to select, and press Enter or click a card to focus its window. Use Esc,
the same shortcut, or a backdrop click to dismiss. With a custom `[keybindings]` table,
add `"alt+shift+o" = "toggle-overview"` to enable the shortcut.

Hold Alt and press Backquote to preview the previous managed window. Repeat to cycle through
windows in most-recent focus order, or hold Shift to reverse. Release Alt to focus the selection
and show its workspace, or press Esc to cancel. A quick Alt+Backquote toggles between your two
most recent windows. Windows still handles Alt+Tab. For custom bindings, add
`"alt+backquote" = "window-switcher next"` and `"alt+shift+backquote" = "window-switcher prev"`.

## Welcome and settings

On the first run loomwm opens a short **welcome tour**; skip it any time with the Skip button
or Esc. Its six steps are Hello, Workflow (modifier Alt, Win or Ctrl+Alt, and the Niri or
Dwindle layout, with animated previews), Accent (six swatches or a custom hex colour),
Practice (a mock desktop that reacts to the real shortcuts you press, plus a five-item
checklist whose rows you can also click), Make it yours (click a shortcut, press the new
keys; conflicts are flagged inline and a modifier is required) and Ready. While the tour is
open loomwm releases its global hotkeys so your key presses reach the practice desktop.
Finishing or skipping writes `[welcome] done = true`; the tour reopens until then. Replay it
with the `welcome` command (palette, `loomc welcome` or a binding).

Open **settings** by clicking the logo at the left of the bar, with the `settings` command, or
from the palette. Sections: General, Appearance (live preview of the bar and the focus
border, accent and border colours, dimming, animations), Shortcuts (searchable, click a key
and press the new one), Layout (default layout and gap), Bar, Input (double-tap speed, key
remaps, mouse bindings, wheel inversion), Taskbar (style, tint, auto-hide), Rules (read-only, with "Open
config file") and About. Every change is validated, written to `config.toml` straight away
with your comments and formatting preserved, and the daemon reloads it; a "Saved" toast
confirms it, and an invalid value is shown as an error and never written.

```toml
[welcome]
done = false   # set to true by the tour; set it back to false to see the tour again
```

## Taskbar

loomwm can restyle the Windows taskbar like TranslucentTB, and hide it while loomwm runs (it has its own bar):

```toml
[taskbar]
style = "clear"     # "normal", "clear", "blur" or "acrylic"
color = "#00000040" # #RRGGBBAA tint for clear and acrylic
hide = false        # auto-hide the taskbar; the previous state comes back on exit
```

The taskbar is restored when loomwm exits. If TranslucentTB is running, loomwm leaves the taskbar alone.

## Keyboard and mouse

loomwm can hook keyboard and mouse input on its own thread (low-level hooks). All of it is off
until you configure it, and the hooks are only installed when something needs them.

**Double-tap triggers.** Bind `double-ctrl`, `double-alt`, `double-shift` or `double-win` like
any other shortcut. The trigger fires when the modifier is pressed and released twice on its
own, with the two presses at most `double_tap_ms` apart (default 300). Pressing any other key
or mouse button in between cancels it, so `Ctrl+C` never fires `double-ctrl`. Left and right
keys count as the same modifier. A double-tap fires when you release the second tap. Windows
and apps still see the modifier presses (for example a lone Win tap still opens Start).

```toml
[keybindings]
"double-ctrl" = "toggle-palette"
```

**Key remapping.** `[input.remap]` makes one key behave as another: `"capslock" = "ctrl"`.
Names are the shortcut key names plus `capslock`, `lctrl`, `rctrl`, `lalt`, `ralt`, `lshift`,
`rshift`, `lwin`, `rwin`, `apps`, `insert`, `delete`, `printscreen`, `scrolllock`, `pause` and
`numlock` (plain `ctrl`, `alt`, `shift` and `win` mean the left key). Remapped keys also work
in loomwm shortcuts and double-taps. When loomwm exits (quit, Ctrl+C, logoff or a crash in
loomwm itself) every remapped key that is still held is released, so no modifier stays stuck.

```toml
[input]
double_tap_ms = 300
invert_wheel = true               # natural vertical scrolling
invert_horizontal_wheel = false

[input.remap]
"capslock" = "ctrl"
```

**Elevated apps.** Windows does not let a normal process see or change input going to
elevated (administrator) apps. Remaps, double-taps and wheel inversion do not apply while such
a window has focus unless loomwm also runs elevated.

## Workspace layouts

Niri, the default, scrolls columns horizontally. Dwindle splits the focused tile in half
for every new tiled window: a wide tile splits into left and right tiles, a tall tile into
top and bottom tiles. Closing a window collapses its parent split. Alt+Arrow focuses a tile
in the requested direction, and adding Shift swaps with that tile. Resize changes the
focused tile’s share of its parent split, within 10–90 %. Column selection, column moves,
width presets, full-width, centring, and balancing only apply to Niri.

`loomc toggle-layout` changes only the focused workspace for the current session, preserving
window order and focus. If you have a custom `[keybindings]` table, add
`"alt+shift+l" = "toggle-layout"`. To choose startup layouts, set `[layout] default` and,
optionally, `layout` on individual `[[workspaces]]` entries. Restart to apply these settings
to existing workspaces. In `loomc state`, each workspace reports its `layout`; in Dwindle,
`columns` lists one window per column in tree order.

## Insights and What's new

loomwm keeps **private activity statistics** on your computer: time focused per app and per
workspace, window switches per hour, the commands you run and daily totals for the last 30
days. Nothing is sampled on a timer (the numbers change only when focus changes), the file
(`%LOCALAPPDATA%\loomwm\insights.json`) is written at most every five minutes and when loomwm
quits, and it never holds window titles, keystrokes or anything that leaves the machine.
Settings > **Insights** draws today and the last 7 days, **Export report** writes a Markdown
report to `Documents\loomwm`, and **Clear data** deletes everything. Turn it off with
`[insights] enabled = false`.

[`CHANGELOG.md`](CHANGELOG.md) is embedded in the program. After an update, loomwm shows a
**What's new** panel once; Settings > **What's new** keeps every version.

## Motion

Loomwm animates its startup logo, bar and panels. Use **Replay motion** in Settings to
preview the launch without restarting. `[animations] enabled` and `speed` apply to the UI
and window movement; Windows' animation preference takes precedence. Tiled windows retain
their native styles, so opening one does not change it into a layered window.

## Configuration

The first run writes a documented default file to `%APPDATA%\loomwm\config.toml`
([source](crates/loom-config/default.toml)). Legacy `layout.gap` values outside 0–200 are clamped,
and an invalid `border.color` falls back to the default. Both are logged without rewriting the file.
If the file has an error, loomwm
starts with the last configuration that worked (or the defaults) and shows a message instead of exiting;
`loomwm --dry-run` checks a file and prints the exact error.

```toml
[layout]
default = "niri"              # "niri" or "dwindle"
gap = 16                      # inner gap, 0–200 px
# outer_gap = 16              # perimeter gap, 0–200 px; omitted follows gap
default_width = 0.5           # new column width, as a fraction of the screen
width_presets = [0.3333333333, 0.5, 0.6666666667]
single_window_fill = true     # a lone window fills the screen
center = "never"              # "never", "always" or "on-overflow"

[animations]
enabled = true
duration_ms = 160             # 0 also disables animations
speed = 1.0                   # 0.5×–2×

[bar]
enabled = true
height = 32                   # 16–96 logical px
radius = 10                   # 0–32 logical px
background_opacity = 0.91     # 0.0–1.0
blur = false                  # frost the bar's backdrop
font_size = 12                # 8–24 logical px
icon_size = 18                # 8–24 logical px
accent = "#17fff9"
hidden_monitors = []          # example: [1] hides the second display's bar
show_labels = true
workspace_label = "both"      # "number" (workspace ID), "name" (label, or ID), "both"
hide_empty_workspaces = false
show_app_icons = true
# max_icons = 6               # 0–16 per chip; omitted means no limit
clock_format = "locale"       # "locale", "24h", or "12h"
clock_seconds = false
date_format = "short"         # "short", "long", or "iso" (YYYY-MM-DD)
show_clock = true             # default zone only; toggles clock and date together
show_focused_title = true     # default zone only
show_stats = true             # default zone only
# left = ["focused-title"]
# center = ["workspaces"]
# right = ["cpu", "ram", "battery", "clock", "date"]

[border]
enabled = true
width = 1                     # 1–8 logical px
color = "#17fff9"

[dim]
enabled = false
strength = 0.05               # black overlay opacity, from 0.0 to 1.0

[welcome]
done = false                  # the first-run tour sets this to true

[insights]
enabled = true                # local activity statistics; false stops collecting

[input]
double_tap_ms = 300          # window for "double-ctrl" style bindings
invert_wheel = false
invert_horizontal_wheel = false

[scratchpads]
labels = { "1" = "Notes" }    # optional names for slots 1–10

[quake]
command = "wezterm-gui.exe"  # executable on PATH or an absolute path; empty by default
height = 0.45                # fraction of the available work area, greater than 0 and at most 1

[[workspaces]]
name = "1"
label = "Web"                 # optional: display “1 Web”; commands still use "1"
# layout = "dwindle"          # optional override for this workspace
# monitor = 1                 # optional pin; omitted = round-robin, out of range = primary

[[rules]]                     # case-insensitive substrings (process = exe file name); all must match
match_process = "spotify.exe"
workspace = "9"
float = true                  # managed and parked with workspace 9, but not tiled

[[rules]]
match_process = "example.exe"
ignore = true                 # leave the window completely unmanaged

[keybindings]
"alt+1" = "workspace 1"
"alt+shift+l" = "toggle-layout"
"alt+shift+e" = "quit"
"ctrl+alt+backquote" = "toggle-quake"
"ctrl+shift+1" = "scratchpad 1"
"ctrl+alt+shift+1" = "scratchpad-assign 1"
```

Open **Settings** with `loomc settings`, the command palette, or the bar logo. The sample
desktop stays visible while you scroll. Changes appear in the preview first, then Settings
saves to `config.toml` and reloads the daemon. A custom colour previews while you type a
valid hex value; press Enter to save it or Esc to cancel typing.

Bar module lists are ordered. An explicit `left`, `center`, or `right` overrides that
zone's defaults. Modules can move across zones, but each may appear at most once.
Use an empty list to clear a zone; the Settings logo stays available on the left.
Monitor indexes are zero-based: primary first, then left to right. Hiding a monitor's
bar also releases its reserved work area for maximized windows. The clock updates once
per minute by default; only a visible clock with seconds enabled ticks every second.

A new window normally joins the active workspace on the monitor containing its centre;
`workspace` rules override that choice. `float = true` keeps the window managed. If you
previously used `float = true` to exclude a window, use `ignore = true` instead.

`toggle-dim` changes dimming for the current session (palette, `loomc`, or a custom binding).
Dimming is suspended when an unmanaged window has focus or while the palette, Overview, or
switcher is open.

Animations use cubic easing and follow the Windows accessibility setting for animation
effects. Parking, returning a parked window, and entering or leaving fullscreen are instant.

Run `loomc scratchpad-assign 1` with a window focused to park it. Run `loomc scratchpad 1`
to summon or park it, and assign it to the same slot again while focused to release it as
a regular floating window. Assigning to an occupied slot leaves it unchanged. Slots are
session-only; closing a window frees its slot. The state returned by `loomc state` includes
each slot's number, window ID, visibility, and optional label.

Quake is disabled until you set `command` to an executable that opens a new window. On
first toggle loomwm waits up to ten seconds for a manageable new window from the launched
process or from an existing process with the same executable name. Already-open windows
are not adopted. Quake takes precedence over workspace placement rules. If no eligible
window opens in time, loomwm logs a warning and the next toggle retries. Toggle an adopted
terminal to park it or show it on the now-focused monitor; closing it also lets the next
toggle launch it again. If you have an existing `[keybindings]` table, add
`"ctrl+alt+backquote" = "toggle-quake"` to enable the shortcut.

Commands (usable in `[keybindings]` and with `loomc`): `focus left|right|up|down`,
`move left|right|up|down`, `focus-first`, `focus-last`, `focus-column <n>`,
`move-column left|right|first|last`, `workspace <name>|next|prev|back`,
`move-to-workspace <name>|next|prev`, `focus-monitor next|prev`, `move-to-monitor next|prev`,
`cycle-width next|prev`, `set-width <0.1-1.0>`, `resize <±fraction>`, `toggle-full-width`,
`toggle-fullscreen`, `toggle-layout`, `toggle-floating`, `balance`, `center`, `close`, `reload`, `quit`,
`toggle-palette`, `toggle-overview`, `welcome`, `settings`, `window-switcher next|prev`, `toggle-dim`,
`scratchpad <1–10>`, `scratchpad-assign <1–10>`, `toggle-quake`,
`exec <command line>` (configured bindings and palette only; refused over IPC).

## Scripting with `loomc`

```powershell
loomc workspace 3        # run any command
loomc state              # current monitors, workspaces, columns and windows as JSON
loomc subscribe          # one JSON line per change, until you stop it
loomc mcp                # expose configuration and Logitech tools to a local MCP client
loomc mcp --preview-only # expose the tools without granting write access
```

Exit codes: 0 ok, 1 error, 2 usage, 3 loomwm not running. The named-pipe protocol is
documented in [crates/loomc/README.md](crates/loomc/README.md), along with the MCP tools.

In **Settings → Assistant**, choose Claude, Codex (ChatGPT), or Gemini. **Install**
copies the official CLI install command and **Sign in** opens its own console.
Claude Code reports authentication status directly; Gemini verifies sign-in when
it first completes a chat. Codex CLI chat remains disabled until its tool
restrictions can be verified.

Alternatively, use **Use API key instead** to paste and save an Anthropic,
OpenAI, or Google API key for the selected provider. With a saved key, including
for ChatGPT, chat streams directly from the provider's API rather than its CLI.
API calls may incur separate charges from your chat subscription. The key is
stored under `%LOCALAPPDATA%\loomwm` using Windows DPAPI for your Windows user,
not in `config.toml`. Settings shows only a masked suffix. **Remove key** removes
it locally and restores the CLI route where available.

The chat sends your prompt, relevant settings and device inventory to the selected
provider. Loomwm does not read or store the CLI's sign-in tokens. Both chat routes
can only preview loomwm changes. Review the diff, then click **Apply** or **Discard**;
**Undo** is available for applied changes in the open Settings window. **Stop**
ends an active response. Logitech changes restart Logi Options+ and are limited to
the supported app and schema listed in [the adapter notes](crates/loom-logi/FORMAT.md).

Under **Use loomwm with other AI apps**, copy the ready-to-paste MCP JSON with the
full path to the installed `loomc.exe`. Add the `mcpServers.loomwm` entry to Claude
Desktop's `%APPDATA%\Claude\claude_desktop_config.json` or Cursor's `.cursor/mcp.json`
(project) or `~/.cursor/mcp.json` (global). These external clients use normal
`loomc mcp`: review the preview before applying. Writes still require explicit
`dry_run: false` and create a backup.

To map generic mouse inputs without vendor software, use Settings → Input to see
current mappings, then edit `[input.mouse_buttons]` in `config.toml` or use the
MCP `set_mouse_button` tool. A mapped press emits one key/chord or loomwm command:

```toml
[input.mouse_buttons]
x1 = { key = "ctrl+tab" }
x2 = { command = "workspace back" }
middle = { key = "escape" }
tilt-left = { command = "focus left" }
tilt-right = { command = "focus right" }
```

Unmapped buttons keep their Windows behavior. A mapped tilt takes precedence over
horizontal wheel inversion. These mappings apply globally, not per device.

## Architecture

```
crates/
├── loom-core    Niri and Dwindle layout engines, workspaces, monitors, commands. No OS code.
├── loom-config  TOML config, hotkey parser, window rules.
├── loom-win32   Win32 daemon: event hooks, hotkeys, placement, parking, IPC server.
├── loom-insights  local activity statistics, Markdown reports and the embedded changelog.
├── loom-bar     workspace bar rendered with GPUI (Zed's GPU UI framework).
├── loomwm       the executable: daemon thread + bar on the main thread.
└── loomc        command-line client for the IPC pipe.
```

- **The engine never touches the OS**: every layout rule is a unit test in `loom-core`.
- **GPUI draws, Win32 manages**: GPUI renders the bar; windows are managed through the Win32 API.
- **Clean-room**: OmniWM (GPL-2.0) inspires the behaviour; no code is copied.

## Roadmap

- [x] Scrolling layout engine, workspaces per monitor, multi-monitor
- [x] Live daemon: event hooks, global hotkeys, off-screen parking, safe restore
- [x] TOML config with reload (hotkey) and window rules
- [x] GPUI workspace bar with application icons
- [x] IPC and `loomc`
- [x] Smooth scroll animations
- [x] Command palette (GPUI)
- [x] Window switcher (GPUI)
- [x] Optional inactive-window dimming
- [x] Overview of the focused monitor’s workspaces (GPUI)
- [x] Dwindle (BSP) layout per workspace
- [x] Welcome tour and settings window (GPUI)

## Contributing

Issues and PRs are welcome. Before opening a PR run:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
```

Layout behaviour changes need a test in `loom-core`. The Win32 code can be linted from Linux
with [`cargo-xwin`](https://github.com/rust-cross/cargo-xwin):
`cargo xwin clippy --workspace --target x86_64-pc-windows-msvc` (needs `llvm-rc` and
`clang-cl` on `PATH`). Release builds from Linux also need GPUI's precompiled shaders: point
`GPUI_SHADERS_DIR` at the `gpui-shaders` artifact of a Windows CI run.

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
