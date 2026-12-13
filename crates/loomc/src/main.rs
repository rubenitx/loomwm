#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "mcp") {
        return mcp(&args[1..]);
    }
    let code = loomc::run(
        &args,
        connect,
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    );
    std::process::ExitCode::from(code as u8)
}

#[cfg(windows)]
fn mcp(args: &[String]) -> std::process::ExitCode {
    use loom_win32::protocol::config::Config;
    use loomc::mcp::{Mode, ReloadPhase};
    use std::{io, process::ExitCode};

    let mode = match args {
        [flag] if flag == "--help" => {
            println!(
                "Usage: loomc mcp [--preview-only]\nServe loomwm settings on MCP stdio (JSON-RPC, one message per line). Preview-only sessions cannot apply or undo changes."
            );
            return ExitCode::SUCCESS;
        }
        [] => Mode::External,
        [flag] if flag == "--preview-only" => Mode::PreviewOnly,
        [flag] if flag == "--settings-approval" => Mode::Approval,
        _ => {
            eprintln!("Usage: loomc mcp [--preview-only]");
            return ExitCode::from(2);
        }
    };

    let path = Config::default_path();
    let result = loomc::mcp::serve(
        io::stdin().lock(),
        &mut io::stdout().lock(),
        path.as_deref(),
        mode,
        || serde_json::from_slice(&daemon_command("state")?).map_err(|error| error.to_string()),
        |path, phase| match phase {
            ReloadPhase::Check => check_config_path(path),
            ReloadPhase::Reload => {
                check_config_path(path)?;
                daemon_command("reload").map(drop)
            }
        },
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("loomc mcp: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
fn daemon_command(command: &str) -> Result<Vec<u8>, String> {
    let (mut output, mut errors) = (Vec::new(), Vec::new());
    match loomc::run(&[command.into()], connect, &mut output, &mut errors) {
        0 => Ok(output),
        _ => Err(String::from_utf8_lossy(&errors).trim_end().into()),
    }
}

#[cfg(windows)]
fn check_config_path(path: &std::path::Path) -> Result<(), String> {
    use std::io::{BufRead, BufReader, Write};

    let check = || -> std::io::Result<bool> {
        let path = path.canonicalize()?;
        let mut pipe = connect()?;
        pipe.write_all(b"{\"query\":\"config-path\"}\n")?;
        pipe.flush()?;
        let mut reply = String::new();
        BufReader::new(pipe).read_line(&mut reply)?;
        let reply: serde_json::Value = serde_json::from_str(&reply)?;
        Ok(reply["ok"] == true
            && reply["path"]
                .as_str()
                .is_some_and(|loaded| path == std::path::Path::new(loaded)))
    };
    match check().map_err(|error| format!("could not check running loomwm config: {error}"))? {
        true => Ok(()),
        false => {
            Err("the running loomwm is not using the default config; refusing to edit it".into())
        }
    }
}

#[cfg(windows)]
fn connect() -> std::io::Result<std::fs::File> {
    use std::{fs::OpenOptions, io, os::windows::fs::OpenOptionsExt};

    use loom_win32::protocol::PIPE_PATH;
    use windows::{
        Win32::{
            Foundation::ERROR_PIPE_BUSY, Storage::FileSystem::SECURITY_IDENTIFICATION,
            System::Pipes::WaitNamedPipeW,
        },
        core::PCWSTR,
    };

    let mut options = OpenOptions::new();
    options
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION.0);
    match options.open(PIPE_PATH) {
        Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => {
            let name: Vec<_> = PIPE_PATH.encode_utf16().chain([0]).collect();
            // SAFETY: name is a live NUL-terminated string; the wait is bounded.
            if !unsafe { WaitNamedPipeW(PCWSTR(name.as_ptr()), 1000) }.as_bool() {
                return Err(io::Error::last_os_error());
            }
            options.open(PIPE_PATH)
        }
        result => result,
    }
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("loomc only runs on Windows");
    std::process::ExitCode::FAILURE
}
