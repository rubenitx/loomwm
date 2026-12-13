//! loomwm command-line entry point.

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::{
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

use loom_core::{LayoutSettings, MonitorId, MonitorInfo, World};

mod autostart;
#[cfg_attr(not(windows), allow(dead_code))]
mod bar_link;
#[cfg(test)]
mod cli_tests;
#[cfg_attr(not(windows), allow(dead_code))]
mod config_fallback;
mod installation;
#[cfg(windows)]
mod startup;

const USAGE: &str = "usage: loomwm [--config <path>] [--no-bar] [--dry-run] [--version] [--help]\n       loomwm autostart enable [--config <path>]\n       loomwm autostart disable|status\n       loomwm install [--no-autostart]\n       loomwm uninstall";

#[derive(Default)]
struct Options {
    config: Option<PathBuf>,
    no_bar: bool,
    dry_run: bool,
}

enum Action {
    Run(Options),
    Autostart(autostart::Action, Option<PathBuf>),
    Install { autostart: bool },
    Uninstall,
    Help,
    Version,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Action, String> {
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => {
                options.config = Some(config_path(&mut args)?);
            }
            "--no-bar" => options.no_bar = true,
            "--dry-run" => options.dry_run = true,
            "-h" | "--help" => return Ok(Action::Help),
            "--version" => return Ok(Action::Version),
            "autostart" if !options.no_bar && !options.dry_run => {
                return parse_autostart(args, options.config);
            }
            "install" | "uninstall"
                if options.config.is_none() && !options.no_bar && !options.dry_run =>
            {
                return parse_installation(arg == "install", args);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(Action::Run(options))
}

fn parse_installation(install: bool, args: impl Iterator<Item = String>) -> Result<Action, String> {
    let mut autostart = true;
    for arg in args {
        match arg.as_str() {
            "--help" | "-h" => return Ok(Action::Help),
            "--no-autostart" if install && autostart => autostart = false,
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    if install {
        Ok(Action::Install { autostart })
    } else {
        Ok(Action::Uninstall)
    }
}

fn config_path(args: &mut impl Iterator<Item = String>) -> Result<PathBuf, String> {
    args.next()
        .filter(|v| !v.is_empty() && !v.starts_with("--"))
        .map(PathBuf::from)
        .ok_or_else(|| "--config needs a path".into())
}

fn parse_autostart(
    mut args: impl Iterator<Item = String>,
    mut config: Option<PathBuf>,
) -> Result<Action, String> {
    use autostart::Action::*;

    const ENABLE_ONLY: &str = "--config is only supported with autostart enable";

    let action = match args.next().as_deref() {
        Some("enable") => Enable,
        Some("disable") => Disable,
        Some("status") => Status,
        Some("-h" | "--help") => return Ok(Action::Help),
        Some(other) => return Err(format!("unknown autostart operation: {other}")),
        None => return Err("autostart needs enable, disable or status".into()),
    };
    if let Some(arg) = args.next() {
        if matches!(arg.as_str(), "-h" | "--help") {
            return Ok(Action::Help);
        }
        if arg != "--config" {
            return Err(format!("unknown argument: {arg}"));
        }
        if action != Enable {
            return Err(ENABLE_ONLY.into());
        }
        config = Some(config_path(&mut args)?);
    }
    if let Some(arg) = args.next() {
        return Err(format!("unknown argument: {arg}"));
    }
    if action != Enable && config.is_some() {
        return Err(ENABLE_ONLY.into());
    }
    Ok(Action::Autostart(action, config))
}

fn dry_run(
    settings: LayoutSettings,
    out: &mut impl Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let area = loom_win32::primary_work_area()?;
    let windows = loom_win32::tileable_windows()?;
    let mut world = World::new(settings, Vec::new());
    world.set_monitors(vec![MonitorInfo {
        id: MonitorId(0),
        name: "Primary".into(),
        bounds: area,
        work_area: area,
    }]);
    for window in &windows {
        world.add_window(window.id, None);
    }

    writeln!(out, "work area: {area:?}")?;
    for placement in world.layout() {
        let title = windows
            .iter()
            .find(|w| w.id == placement.id)
            .map_or("?", |w| w.title.as_str());
        let marker = if placement.visible { ' ' } else { '~' };
        writeln!(out, "{marker} {:?} {title}", placement.rect)?;
    }
    writeln!(out, "dry run: no windows were moved")?;
    Ok(())
}

#[cfg(windows)]
const SHUTDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

#[cfg(windows)]
fn run(options: Options, out: &mut impl Write) -> Result<(), Box<dyn std::error::Error>> {
    // Launching loomwm again (Start menu, Raycast…) while it runs opens its settings instead.
    if !options.dry_run && open_running_settings() {
        return Ok(());
    }
    if !options.dry_run {
        startup::init_log()?;
    }
    let (config, path, notice) = startup::config(options.config, options.dry_run)?;
    if options.dry_run {
        return dry_run(config.layout, out);
    }
    let notice_free = notice.is_none();
    match notice {
        Some(notice) => {
            log::error!("{notice}");
            loom_win32::show_notice("loomwm: configuration error", &notice);
        }
        None => startup::remember_good(&path),
    }
    let show_bar = !options.no_bar;
    let bar = loom_bar::BarConfig::from(&config.bar);
    // A broken config falls back to defaults that cannot be saved to: no tour until it is fixed.
    let open_welcome = !config.welcome.done && notice_free;
    let insights = loom_insights::Insights::open(
        loom_insights::store::insights_path(),
        config.insights.enabled,
        loom_win32::activity_clock,
    );
    if open_welcome {
        remember_fresh_install();
    }
    let daemon = loom_win32::daemon::spawn_with_insights(
        config,
        Some(path.clone()),
        !show_bar,
        Some(insights.clone()),
    )?;
    let restored = daemon.restoration();
    std::thread::Builder::new()
        .name("loomwm-shutdown".into())
        .spawn(move || {
            if restored.recv().is_ok() {
                // Only start the grace period once restoration has run on the WM thread.
                std::thread::sleep(SHUTDOWN_GRACE);
                loom_bar::shutdown_appbars();
                std::process::exit(0);
            }
        })?;
    run_bar(&daemon, bar, show_bar, open_welcome, path, insights);
    let joined = std::time::Instant::now();
    let result = daemon.join_timeout(SHUTDOWN_GRACE);
    log::info!("shutdown: daemon join {} ms", joined.elapsed().as_millis());
    Ok(result?)
}

/// A first install gets the welcome tour, not a "What's new" for the version it just installed.
#[cfg(windows)]
fn remember_fresh_install() {
    use loom_insights::{State, store::state_path};

    let Some(path) = state_path() else { return };
    if State::load(&path).last_seen_version.is_some() {
        return;
    }
    let state = State {
        last_seen_version: Some(env!("CARGO_PKG_VERSION").to_owned()),
    };
    if let Err(error) = state.save(&path) {
        log::warn!("could not remember the installed version: {error}");
    }
}

/// Asks a running daemon to show its settings; shutdown or a failed handoff falls through
/// to daemon startup, which waits for the previous owner of the instance mutex.
#[cfg(windows)]
fn open_running_settings() -> bool {
    loom_win32::protocol::open_running_settings()
}

#[cfg(test)]
#[test]
fn second_launch_requires_an_explicit_success_reply() {
    for reply in ["{\"ok\":true}\n", "{ \"ok\": true }\n"] {
        assert!(
            loom_win32::protocol::reply_ok(reply.as_bytes()),
            "{reply:?}"
        );
    }
    for reply in [
        "{\"ok\":false,\"error\":\"shutting down\"}\n",
        "{\"ok\":false,\"details\":{\"ok\":true}}\n",
        "{\"ok\":true",
        "{\"ok\":\"true\"}\n",
        "",
    ] {
        assert!(
            !loom_win32::protocol::reply_ok(reply.as_bytes()),
            "{reply:?}"
        );
    }
}

/// Runs the GPUI bar on this thread until the daemon stops publishing updates.
#[cfg(windows)]
fn run_bar(
    daemon: &loom_win32::daemon::DaemonHandle,
    config: loom_bar::BarConfig,
    show_bar: bool,
    open_welcome: bool,
    config_path: PathBuf,
    insights: loom_insights::Insights,
) {
    use std::sync::mpsc;
    use std::thread;

    use loom_bar::BarAction;

    let (model_tx, model_rx) = mpsc::channel();
    let updates = daemon.updates();
    // Only the forwarder owns model_tx; UI actions and edit results cannot keep it alive.
    thread::spawn(move || {
        for update in updates {
            if model_tx.send(bar_link::bar_model(update)).is_err() {
                break;
            }
        }
    });

    let (action_tx, action_rx) = mpsc::channel();
    let (edit_tx, edit_rx) = mpsc::channel();
    let commands = daemon.sender();
    let edited_path = config_path.clone();
    let restored = daemon.restoration();
    thread::spawn(move || {
        while let Err(mpsc::TryRecvError::Empty) = restored.try_recv() {
            let Ok(action) = action_rx.recv() else { break };
            if let BarAction::EditConfig(edit) = &action {
                // Validated and written here; the daemon then reloads the file it just read.
                let outcome = bar_link::apply_edit(&edited_path, edit);
                if outcome.is_ok()
                    && let Err(error) = commands.send(loom_core::Command::Reload)
                {
                    log::warn!("reload after a settings change failed: {error}");
                }
                let _ = edit_tx.send(outcome);
                continue;
            }
            let result = bar_link::send_action(&commands, action);
            if let Err(error) = result {
                log::warn!("bar action dropped: {error}");
            }
        }
        let _ = commands.key_capture_disconnected();
        let _ = commands.set_overlay_visible(false);
    });

    let commands = daemon.sender();
    let restored = daemon.restoration();
    let finished = daemon.shutdown_completion();
    let options = loom_bar::UiOptions {
        show_bar,
        open_welcome,
        activate_window: Some(loom_win32::activate_own_window),
        config_path: Some(config_path),
        edit_results: Some(edit_rx),
        insights: Some(insights),
        state_path: loom_insights::store::state_path(),
        quit_started: Some(daemon.quit_started()),
        on_quit: Some(Box::new(move || {
            // GPUI can exit the process from its WM_ENDSESSION handler. Request restoration
            // ourselves rather than relying on Windows delivering the broadcast to the WM first.
            if restored.try_recv() == Err(mpsc::TryRecvError::Empty) {
                let _ = commands.send(loom_core::Command::Quit);
            }
            // Leave early only once the daemon has finished (restoration, Insights flush,
            // hooks). Dropping GPUI's renderer, text system and platform window only delays
            // exit. Otherwise fall back to the normal path, which joins and reports errors.
            if finished.recv_timeout(SHUTDOWN_GRACE).is_ok() {
                log::info!("shutdown: exiting the process after the GPUI quit callback");
                exit_now();
            }
            log::warn!("shutdown: daemon did not finish in time; continuing normal teardown");
        })),
    };
    loom_bar::run_with_options(config, options, model_rx, action_tx);
}

#[cfg(not(windows))]
fn run(options: Options, out: &mut impl Write) -> Result<(), Box<dyn std::error::Error>> {
    if options.dry_run {
        return dry_run(LayoutSettings::default(), out);
    }
    Err(loom_win32::Error::Unsupported.into())
}

fn execute(args: impl Iterator<Item = String>, out: &mut impl Write, err: &mut impl Write) -> u8 {
    let action = match parse(args) {
        Ok(action) => action,
        Err(message) => {
            let _ = writeln!(err, "{message}\n{USAGE}");
            return 2;
        }
    };
    let result = match action {
        Action::Help => writeln!(out, "{USAGE}").map_err(Into::into),
        Action::Version => {
            writeln!(out, "loomwm {}", env!("CARGO_PKG_VERSION")).map_err(Into::into)
        }
        Action::Run(options) => run(options, out),
        Action::Install { autostart } => installation::install(autostart, out),
        Action::Uninstall => installation::uninstall(out),
        Action::Autostart(action, config) => autostart::run(action, config.as_deref())
            .and_then(|message| writeln!(out, "{message}"))
            .map_err(Into::into),
    };
    if let Err(error) = result {
        let _ = writeln!(err, "loomwm: {error}");
        return 1;
    }
    0
}

/// A GUI-subsystem process starts without standard handles. When launched from a terminal,
/// attach to it and point stdout/stderr at its console unless they were redirected, so CLI
/// output and errors still show up. Launches from Start/Raycast have no console to attach to.
#[cfg(windows)]
fn attach_parent_console() {
    use windows::Win32::{
        Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE},
        Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        },
        System::Console::{
            ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE,
            STD_OUTPUT_HANDLE, SetStdHandle,
        },
    };
    use windows::core::w;

    fn missing(kind: STD_HANDLE) -> bool {
        // SAFETY: GetStdHandle only reads the process parameter block.
        unsafe { GetStdHandle(kind) }.map_or(true, |handle| {
            handle.is_invalid() || handle == HANDLE::default()
        })
    }

    let (out_missing, err_missing) = (missing(STD_OUTPUT_HANDLE), missing(STD_ERROR_HANDLE));
    // SAFETY: attaching to the parent's console has no preconditions; failure means no terminal.
    if !(out_missing || err_missing) || unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_err() {
        return;
    }
    // SAFETY: CONOUT$ is the attached console's screen buffer; the handle lives for the process.
    let Ok(console) = (unsafe {
        CreateFileW(
            w!("CONOUT$"),
            (GENERIC_READ | GENERIC_WRITE).0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }) else {
        return;
    };
    // SAFETY: `console` is a valid handle owned by the process for its whole lifetime.
    unsafe {
        if out_missing {
            let _ = SetStdHandle(STD_OUTPUT_HANDLE, console);
        }
        if err_missing {
            let _ = SetStdHandle(STD_ERROR_HANDLE, console);
        }
    }
}

fn main() -> ExitCode {
    #[cfg(windows)]
    attach_parent_console();
    ExitCode::from(execute(
        std::env::args().skip(1),
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

#[cfg(windows)]
/// Leave without running DLL detach handlers: the graphics stack's process-detach teardown
/// adds about a second after every window and the daemon are already gone.
fn exit_now() -> ! {
    log::logger().flush();
    // SAFETY: terminating the current process; all state that must persist was flushed.
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
    std::process::exit(0)
}
