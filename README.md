<div align="center">
<img src="assets/logo/loomwm.png" width="168" alt="Three panes of glass; the one in the middle is lit">

# loomwm

**Your windows, side by side on an endless strip.**
A scrolling window manager for Windows, with everything it has to say in three islands at the top of the screen.

<img src="assets/media/demo.webp" alt="Walking along the strip, giving a window the whole screen, holding Alt to see the shortcuts, stepping back to see every workspace, carrying a window to a new one, searching and opening the settings">
</div>

Opening a window never squeezes the ones you are using: it takes its place on the strip and the view slides to it. What does
not fit waits just outside, one key away. It is the way of [niri](https://github.com/niri-wm/niri) and
[OmniWM](https://github.com/OmniNull/OmniWM), made for Windows from the first line.

## Install

Windows 11. No administrator.

```powershell
irm https://github.com/rubenitx/loomwm/releases/latest/download/install.ps1 | iex
```

A short welcome opens the first time. Each page shows one idea in motion on a model of your desk, then you try it with the
real keys and set it up right there: look, width, gap, taskbar, light. Nothing of yours moves until you leave it. It comes back
any time from Settings, General.

To take it away, settings included: `.\install.ps1 -Remove`.

## The first minute

| Keys | |
| --- | --- |
| <kbd>Alt</kbd> <kbd>←</kbd> <kbd>→</kbd> | Walk along the strip, and on to the next monitor |
| <kbd>Alt</kbd> <kbd>↑</kbd> <kbd>↓</kbd> | The window above or below, and then the next workspace |
| add <kbd>Shift</kbd> | The same, taking the window along |
| <kbd>Alt</kbd> <kbd>Space</kbd> | Search windows, programs and everything loomwm can do |
| <kbd>Alt</kbd> <kbd>Shift</kbd> <kbd>O</kbd> | Step back and see every workspace, live; drag windows between them |
| <kbd>Alt</kbd> <kbd>.</kbd> <kbd>,</kbd> | Next width, previous width |
| <kbd>Alt</kbd> <kbd>1</kbd> … <kbd>9</kbd> | Go to a workspace; with <kbd>Shift</kbd>, send the window there |
| <kbd>Alt</kbd> <kbd>Shift</kbd> <kbd>M</kbd> | Turn the strip into a mosaic, and back |
| <kbd>Alt</kbd> <kbd>/</kbd> | Settings |
| <kbd>Alt</kbd> <kbd>Shift</kbd> <kbd>/</kbd> | The panel under the clock: calendar, sound, pause |

Keys are named as on an American keyboard; loomwm shows yours (on a Spanish one, <kbd>/</kbd> is <kbd>Ç</kbd>).

Do not remember one? Hold <kbd>Alt</kbd> alone for a moment and the island in the middle shows what it does with the other keys;
let go and it is gone (`remind = false` under `[keys]` turns it off).

With <kbd>Alt</kbd> held, the mouse moves windows (left button), resizes them (right button) and walks along the strip (wheel, or two fingers on a touchpad).
Every shortcut can be changed in the settings, where you also see what each one does before using it. Letters always go with
<kbd>Shift</kbd>, so menus, terminals and editors keep theirs.

The settings, the welcome and the panel under the clock work from the keyboard too: <kbd>Tab</kbd> walks, <kbd>Enter</kbd>
presses, <kbd>←</kbd> <kbd>→</kbd> change what is in hand.

<table>
<tr>
<td width="50%"><img src="assets/media/welcome.webp" alt="A page of the welcome: a model of the desk where the strip goes on outside the monitor, the keys to press and what can be chosen"><br>The welcome: each idea in motion, then your turn, and it is set up as you go.</td>
<td width="50%"><img src="assets/media/reminder.webp" alt="The island in the middle shows twelve shortcuts"><br>Hold your key and the island in the middle shows what it does.</td>
</tr>
<tr>
<td><img src="assets/media/overview.webp" alt="Every workspace at once, with live windows that wear the icon of their program"><br>Every workspace, live. Carry windows from one to another.</td>
<td><img src="assets/media/search.webp" alt="The island in the middle has become a search"><br>The same island becomes the search.</td>
</tr>
<tr>
<td><img src="assets/media/settings.webp" alt="Settings on a light material, under a model of the desk"><br>The settings, around a working model of your own monitors. Porcelain by day, obsidian by night.</td>
<td><img src="assets/media/clock.webp" alt="A panel with the month, the sound, processor and memory"><br>Under the clock: the month, the sound and how busy the computer is.</td>
</tr>
</table>

## What you can count on

- **Programs are left in peace.** While windows travel you see live images of them; the real ones are placed once, at their
  final size. A video or a game that takes the whole screen keeps it. Dialogs go with their window.
- **No window is ever lost.** A second process, asleep, watches the first. If loomwm dies, it brings back every window that
  was out of sight and starts it again with the desk as it was: workspaces, order, widths.
- **It always answers.** What takes long, like the disk, is done apart. A frozen program is never waited for, and when the
  computer is busy your keys go first.
- **It costs next to nothing.** The animations run inside Windows' own compositor, so nothing of ours runs while you work.

| Measured on Windows Server 2025, 4 cores, no graphics card | |
| --- | --- |
| At rest, nine windows | 0 ms of processor in 20 s |
| A terminal whose title spins twelve times a second | 0 ms of processor in 10 s |
| 6,400 commands at random, programs opening and closing | 26 MB of private memory, 3 ms of processor each |
| Every processor busy with something else | The strip answers a key in a tenth of a second, a quarter at worst |
| Download | 1.7 MB, two programs, nothing else to install |

- **Several monitors**, each with its own strip and scale. Unplug one and its workspaces wait on another; plug it again and they
  go back, each window to its place.
- **English and Spanish**, as Windows is set.

## Make it yours

Everything is in the settings (<kbd>Alt</kbd> <kbd>/</kbd>) and, as text, in `%APPDATA%\loomwm\settings.toml`. Saving the file applies it;
a mistake in it is told on the islands and the rest keeps working.

```toml
[look]
appearance = "auto"            # "dark" is obsidian, "light" is porcelain
light = "app"                  # the light takes the colour of each program; or a fixed one, "#ffc46b"

[input]
remap = { capslock = "ctrl" }  # a key that acts as another, without touching the registry
double_tap = { ctrl = "search" }
natural_scroll = true

[[workspace]]
number = 1
name = "Mail"

[[rule]]
app = "outlook.exe"
space = 1
```

Scripts have `loomc`: `loomc list` shows every command, `loomc workspace-2` runs one and `loomc state` tells what loomwm sees.

## Questions

**Can it work with PowerToys, Raycast or Flow Launcher?** Yes: launchers are never touched. If one of them already has a shortcut of
loomwm, the settings say so beside it.

**Windows 10?** Not tested yet.

**Windows run as administrator?** Windows does not let other programs move them, so they stay where they are, unless loomwm runs as
administrator too.

**What does it change in Windows?** It turns off Windows' own snapping while it runs, and turns it on again when it leaves. If you choose to
hide the taskbar, it comes back too. It writes nothing outside your profile.

## How it is made

loomwm is written in [Blood](https://blood-lang.org), all of it, down to the calls to Windows.

| Package | |
| --- | --- |
| `core` | The strip, workspaces, monitors, rules and settings. Pure arithmetic, no Windows in it: every behaviour is a test, and a random one that uses it thousands of times |
| `glass` | The look: layout, springs, light, glyphs and shapes |
| `win` | Windows as Blood sees it: windows, compositor, input, processes |
| `app` | The islands, the stage where windows travel, the overview and the guardian |
| `cli` | `loomc` |

```sh
blood test core glass app win cli   # on any system
./tools/build.ps1                   # on Windows: loomwm.exe and loomc.exe in dist/
./tools/e2e/run.ps1                 # uses it on a real desktop and checks every window; not on the one you are working on
```

Blood is young (0.0.29) and so is this program. If something goes wrong, `%LOCALAPPDATA%\loomwm\log.txt` tells what, and
an [issue](https://github.com/rubenitx/loomwm/issues) with it is the best help.

## Licence

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), as you prefer. The typeface is a cut of
[SN Pro](https://github.com/supernotes/sn-pro), under the [Open Font License](assets/font/OFL.txt).
