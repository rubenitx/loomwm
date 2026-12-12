//! loomwm entry point.
//!
//! Milestone 0: discover the current windows, lay them out as scrolling
//! columns on the primary monitor and print the plan. `--apply` actually
//! moves the windows. The event loop and hotkeys arrive in milestone 1.

use std::process::ExitCode;

use loom_core::{LayoutSettings, Strip};

const USAGE: &str = "usage: loomwm [--apply] [--gap <px>] [--width <0.1-1.0>]";

struct Options {
    apply: bool,
    gap: i32,
    width: f32,
}

fn parse(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options {
        apply: false,
        gap: 16,
        width: 0.5,
    };
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--apply" => options.apply = true,
            "--gap" => {
                let value = args.next().ok_or("--gap needs a value")?;
                options.gap = value.parse().map_err(|_| format!("invalid gap: {value}"))?;
            }
            "--width" => {
                let value = args.next().ok_or("--width needs a value")?;
                options.width = value
                    .parse()
                    .map_err(|_| format!("invalid width: {value}"))?;
            }
            "-h" | "--help" => return Err(USAGE.to_owned()),
            other => return Err(format!("unknown argument: {other}\n{USAGE}")),
        }
    }
    Ok(options)
}

fn run(options: Options) -> Result<(), Box<dyn std::error::Error>> {
    let area = loom_win32::primary_work_area()?;
    let windows = loom_win32::tileable_windows()?;

    let mut strip = Strip::new(LayoutSettings {
        gap: options.gap,
        default_width: options.width,
        ..LayoutSettings::default()
    });
    for window in &windows {
        strip.add_window(window.id);
    }
    let placements = strip.layout(area);

    println!("work area: {area:?}");
    for placement in &placements {
        let title = windows
            .iter()
            .find(|w| w.id == placement.id)
            .map_or("?", |w| w.title.as_str());
        let marker = if placement.visible { ' ' } else { '~' };
        println!("{marker} {:?} {title}", placement.rect);
    }

    if options.apply {
        loom_win32::apply(&placements)?;
        println!("applied {} placements", placements.len());
    } else {
        println!("dry run: pass --apply to move the windows");
    }
    Ok(())
}

fn main() -> ExitCode {
    let options = match parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    match run(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("loomwm: {error}");
            ExitCode::FAILURE
        }
    }
}
