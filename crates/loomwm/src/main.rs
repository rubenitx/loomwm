//! loomwm command-line entry point.

use std::{
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

use loom_core::{LayoutSettings, Strip};

#[cfg(test)]
mod cli_tests;
#[cfg(windows)]
mod startup;

const USAGE: &str = "usage: loomwm [--config <path>] [--no-bar] [--dry-run] [--version] [--help]";

#[derive(Default)]
struct Options {
    config: Option<PathBuf>,
    no_bar: bool,
    dry_run: bool,
}

enum Action {
    Run(Options),
    Help,
    Version,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Action, String> {
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => {
                let value = args
                    .next()
                    .filter(|v| !v.is_empty() && !v.starts_with("--"))
                    .ok_or("--config needs a path")?;
                options.config = Some(value.into());
            }
            "--no-bar" => options.no_bar = true,
            "--dry-run" => options.dry_run = true,
            "-h" | "--help" => return Ok(Action::Help),
            "--version" => return Ok(Action::Version),
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(Action::Run(options))
}

fn dry_run(
    settings: LayoutSettings,
    out: &mut impl Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let area = loom_win32::primary_work_area()?;
    let windows = loom_win32::tileable_windows()?;
    let mut strip = Strip::new(settings);
    for window in &windows {
        strip.add_window(window.id);
    }

    writeln!(out, "work area: {area:?}")?;
    for placement in strip.layout(area) {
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
fn run(options: Options, out: &mut impl Write) -> Result<(), Box<dyn std::error::Error>> {
    let (config, path) = startup::config(options.config, options.dry_run)?;
    if options.dry_run {
        return dry_run(config.layout, out);
    }
    startup::init_log()?;
    loom_win32::daemon::spawn_with_config_path(config, Some(path), options.no_bar)?.join()?;
    Ok(())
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
    };
    if let Err(error) = result {
        let _ = writeln!(err, "loomwm: {error}");
        return 1;
    }
    0
}

fn main() -> ExitCode {
    ExitCode::from(execute(
        std::env::args().skip(1),
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}
