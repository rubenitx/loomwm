# loomwm

**A scrolling tiling window manager for Windows, written in Rust with a GPUI-rendered shell.**

loomwm brings the niri / OmniWM way of working to Windows: windows live in **columns on an
infinite horizontal strip**, and your monitor is a viewport that scrolls over it. Opening a
window never squeezes the others; it just adds a column to the right.

> **Status: pre-alpha.** The daemon tiles windows and registers global hotkeys. The bar is not
> wired into the daemon yet. Do not use it as your daily driver.

## Why

| | GlazeWM | komorebi | OmniWM (macOS) | **loomwm** |
| --- | --- | --- | --- | --- |
| Platform | Windows | Windows | macOS only | Windows |
| Model | i3 tree | BSP + basic scrolling | niri columns + Dwindle BSP | niri columns first, Dwindle later |
| Bar | Zebar (web stack) | komorebi-bar (egui) | built-in | **built-in, GPUI (GPU)** |
| Command palette | no | no | yes | planned |

The goal is one coherent tool (window manager, bar, palette, IPC) instead of stitching
GlazeWM, Zebar and AutoHotkey together.

## Architecture

```
crates/
├── loom-core   pure layout engine (strip, columns, viewport). No OS code, fully unit-tested.
├── loom-win32  Win32 backend: discover HWNDs, read the work area, move windows.
├── loomwm      the window manager binary (wires core + backend).
└── loom-bar    status bar rendered with GPUI (Zed's GPU UI framework).
```

Design rules:

- **The engine never touches the OS.** Every layout rule is a unit test in `loom-core`.
- **GPUI draws, Win32 manages.** GPUI renders the bar, overlays and palette; window
  management goes through the Win32 API directly.
- **Clean-room.** OmniWM (GPL-2.0, Swift) inspires the behaviour; no code is copied.

## Try it (Windows)

Requirements: Rust stable (MSVC toolchain) and the Visual Studio C++ build tools with a Windows SDK.

```powershell
git clone https://github.com/rubenitx/loomwm
cd loomwm
cargo run -p loomwm -- --no-bar   # starts the daemon without reserving bar space
cargo run -p loomwm -- --dry-run  # prints a one-shot layout without moving windows
```

Use `--config <path>` to override `%APPDATA%\loomwm\config.toml`, or `--help` to list options.
Quit with Alt+Shift+E or Ctrl+C to restore managed windows. Logs are written to
`%LOCALAPPDATA%\loomwm\loomwm.log`.

Prebuilt binaries for every push are attached to the CI run as the `loomwm-windows-x64` artifact.

## Roadmap

- [x] **M0** Layout engine (columns, focus, move, consume/expel, viewport scroll), one-shot tiling, bar window.
- [ ] **M1** Daemon: `SetWinEventHook` for window open/close/focus, global hotkeys, live re-layout.
- [ ] **M2** Workspaces per monitor, multi-monitor, hide off-screen columns (cloaking).
- [ ] **M3** Config file (TOML) with hot reload, window rules.
- [ ] **M4** IPC + `loomc` CLI; bar shows workspaces, columns and focused window.
- [ ] **M5** Smooth scroll animations, command palette (GPUI), Dwindle BSP layout.

## Contributing

Issues and PRs are welcome. Run `cargo fmt`, `cargo clippy --workspace --all-targets` and
`cargo test --workspace` before opening a PR. Layout behaviour changes need a test in `loom-core`.

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
