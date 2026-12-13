use super::{Action, execute, parse};

const EXPECTED_USAGE: &str = "usage: loomwm [--config <path>] [--no-bar] [--dry-run] [--version] [--help]\n       loomwm autostart enable [--config <path>]\n       loomwm autostart disable|status\n       loomwm install [--no-autostart]\n       loomwm uninstall\n";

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
        (0, EXPECTED_USAGE.into(), String::new())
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
    let usage = EXPECTED_USAGE;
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

#[test]
fn rejects_malformed_autostart_commands_before_touching_the_registry() {
    for (args, message) in [
        (
            &["autostart"][..],
            "autostart needs enable, disable or status",
        ),
        (
            &["autostart", "other"][..],
            "unknown autostart operation: other",
        ),
        (
            &["autostart", "enable", "--config"][..],
            "--config needs a path",
        ),
        (
            &["autostart", "disable", "extra"][..],
            "unknown argument: extra",
        ),
        (
            &["--config", "my.toml", "autostart", "status"][..],
            "--config is only supported with autostart enable",
        ),
    ] {
        assert_eq!(
            invoke(args),
            (2, String::new(), format!("{message}\n{EXPECTED_USAGE}"))
        );
    }
    assert_eq!(invoke(&["autostart", "--help"]), invoke(&["--help"]));
}

#[test]
fn rejects_config_for_disable_and_status_consistently() {
    for operation in ["disable", "status"] {
        for args in [
            vec!["autostart", operation, "--config", "my.toml"],
            vec!["autostart", operation, "--config"],
            vec!["--config", "my.toml", "autostart", operation],
        ] {
            assert_eq!(
                invoke(&args),
                (
                    2,
                    String::new(),
                    format!("--config is only supported with autostart enable\n{EXPECTED_USAGE}")
                )
            );
        }
    }
}

#[cfg(not(windows))]
#[test]
fn autostart_accepts_every_operation_but_requires_windows() {
    for args in [
        &["autostart", "enable"][..],
        &["autostart", "enable", "--config", "my config.toml"],
        &["--config", "my config.toml", "autostart", "enable"],
        &["autostart", "disable"],
        &["autostart", "status"],
    ] {
        assert_eq!(
            invoke(args),
            (
                1,
                String::new(),
                "loomwm: autostart is only supported on Windows\n".into()
            )
        );
    }
}

#[test]
fn install_enables_autostart_unless_explicitly_skipped() {
    for (args, expected) in [
        (&["install"][..], true),
        (&["install", "--no-autostart"][..], false),
    ] {
        assert!(
            matches!(parse(args.iter().copied().map(String::from)), Ok(Action::Install { autostart }) if autostart == expected)
        );
    }
    assert!(matches!(
        parse(["uninstall".into()].into_iter()),
        Ok(Action::Uninstall)
    ));
}

#[test]
fn install_and_uninstall_help_does_not_run_the_commands() {
    for command in ["install", "uninstall"] {
        assert_eq!(
            invoke(&[command, "--help"]),
            (0, EXPECTED_USAGE.into(), String::new())
        );
        assert_eq!(invoke(&[command, "-h"]), invoke(&[command, "--help"]));
    }
}

#[test]
fn installation_rejects_unsupported_and_duplicate_options() {
    for (args, option) in [
        (&["install", "--config", "other.toml"][..], "--config"),
        (
            &["install", "--no-autostart", "--no-autostart"][..],
            "--no-autostart",
        ),
        (&["uninstall", "--no-autostart"][..], "--no-autostart"),
        (&["--no-bar", "install"][..], "install"),
        (&["--dry-run", "uninstall"][..], "uninstall"),
        (&["--config", "other.toml", "install"][..], "install"),
        (&["--no-autostart"][..], "--no-autostart"),
        (
            &["autostart", "enable", "--no-autostart"][..],
            "--no-autostart",
        ),
    ] {
        assert_eq!(
            invoke(args),
            (
                2,
                String::new(),
                format!("unknown argument: {option}\n{EXPECTED_USAGE}")
            )
        );
    }
}

#[cfg(not(windows))]
#[test]
fn installation_commands_are_recognized_but_require_windows() {
    for args in [
        &["install"][..],
        &["install", "--no-autostart"],
        &["uninstall"],
    ] {
        assert_eq!(
            invoke(args),
            (
                1,
                String::new(),
                format!("loomwm: {} is only supported on Windows\n", args[0])
            )
        );
    }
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
