use super::{Action, execute, parse};

fn invoke(args: &[&str]) -> (u8, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = execute(args.iter().copied().map(String::from), &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn accepts_daemon_and_dry_run_options() {
    let Ok(Action::Run(options)) = parse(
        ["--config", "config.toml", "--no-bar", "--dry-run"]
            .map(String::from)
            .into_iter(),
    ) else {
        panic!("expected run options")
    };
    assert_eq!(
        options.config.as_deref(),
        Some(std::path::Path::new("config.toml"))
    );
    assert!(options.no_bar && options.dry_run);
}

#[test]
fn help_and_version_are_successful_without_windows_or_config() {
    assert_eq!(
        invoke(&["--help"]),
        (
            0,
            "usage: loomwm [--config <path>] [--no-bar] [--dry-run] [--version] [--help]\n".into(),
            String::new()
        )
    );
    assert_eq!(invoke(&["-h"]), invoke(&["--help"]));
    assert_eq!(
        invoke(&["--version"]),
        (
            0,
            format!("loomwm {}\n", env!("CARGO_PKG_VERSION")),
            String::new()
        )
    );
}

#[test]
fn rejects_missing_config_and_unknown_arguments() {
    let usage = "usage: loomwm [--config <path>] [--no-bar] [--dry-run] [--version] [--help]\n";
    for args in [vec!["--config"], vec!["--config", "--no-bar"]] {
        assert_eq!(
            invoke(&args),
            (2, String::new(), format!("--config needs a path\n{usage}"))
        );
    }
    assert_eq!(
        invoke(&["--unknown"]),
        (
            2,
            String::new(),
            format!("unknown argument: --unknown\n{usage}")
        )
    );
}

#[cfg(not(windows))]
#[test]
fn daemon_and_dry_run_are_unsupported_off_windows() {
    for args in [
        vec![],
        vec!["--dry-run", "--no-bar"],
        vec!["--config", "unused.toml"],
    ] {
        assert_eq!(
            invoke(&args),
            (
                1,
                String::new(),
                "loomwm: loomwm only manages windows on Windows\n".into()
            )
        );
    }
}
