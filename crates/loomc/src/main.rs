#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let code = loomc::run(
        &args,
        connect,
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    );
    std::process::ExitCode::from(code as u8)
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
