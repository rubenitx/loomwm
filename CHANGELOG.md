# Changelog

All notable changes to loomwm are listed here, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). This file is embedded in the program:
loomwm shows the newest section once after an update, and Settings keeps the whole list.

## [0.1.0] - Unreleased

### Added

- Scrolling columns in the niri style, with width presets, full width, fullscreen, centring, stacking and column moves.
- Dwindle layout per workspace, and smooth window transitions between layouts.
- Workspaces per monitor with labels, back and forth, cycling and moving windows between them.
- A GPU-rendered workspace bar with the focused window, one chip per workspace with real app icons, system stats and a clock. It reserves its space like the taskbar, so maximized windows stop below it.
- Floating windows, ignore rules, scratchpads and a Quake terminal drop-down.
- Command palette, workspace overview with live thumbnails and a most-recently-used window switcher.
- Optional dimming of inactive windows and a focus border in your accent colour.
- Double-tap modifier triggers, key remapping and mouse wheel inversion.
- Taskbar styles (clear, blur, acrylic) and auto-hide, like TranslucentTB.
- A skippable welcome tour and a Settings window that edits `config.toml` live, keeping your comments.
- Customization with a live preview: bar modules and their order, per-monitor bars, height, radius, opacity, blur, fonts, icon size, workspace chip style, clock and date formats, gaps, border width and colour, animation speed.
- Animations: launch splash, quit fade, overlay and page transitions, a gliding workspace highlight and a focus ring that follows window drags. They obey Windows' reduced-motion setting and `[animations]`.
- Insights: private activity statistics kept on your computer only. Focused time per app and workspace, window switches per hour, daily totals and your most used commands, with a Settings page of charts and an "Export report" button that writes a Markdown report to Documents\loomwm. Turn it off with `[insights] enabled = false`, or clear it at any time.
- What's new: this changelog, shown once after an update and always available in Settings.
- `loomc` command-line client and a named-pipe IPC to script everything.
- `loomwm autostart enable|disable|status`, and launching loomwm again opens the running instance's settings.

### Changed

- Idle CPU use dropped by about 40 %: no console window, lock-free input hooks and event-driven UI timers.
- A broken configuration no longer stops loomwm: it starts with the last working one and tells you why.
- Legacy `layout.gap` values above the limit and malformed border colours are corrected instead of rejected.

### Fixed

- Every managed window is put back on screen when loomwm exits, however it ends.
- A stuck previous process can no longer block a new start.
