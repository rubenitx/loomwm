use std::io;
#[cfg(not(windows))]
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Enable,
    Disable,
    Status,
}

/// The Run value is executed directly by Windows, not by a shell. Quote both paths
/// using Windows argument rules; a final backslash must not escape the closing quote.
#[cfg(any(windows, test))]
fn command_line(exe: &[u16], config: Option<&[u16]>) -> Vec<u16> {
    fn quote(out: &mut Vec<u16>, path: &[u16]) {
        const QUOTE: u16 = b'"' as u16;
        const SLASH: u16 = b'\\' as u16;
        out.push(QUOTE);
        let mut slashes = 0;
        for &unit in path {
            match unit {
                SLASH => slashes += 1,
                _ => {
                    out.extend(std::iter::repeat_n(SLASH, slashes));
                    if unit == QUOTE {
                        out.extend(std::iter::repeat_n(SLASH, slashes + 1));
                    }
                    out.push(unit);
                    slashes = 0;
                }
            }
        }
        out.extend(std::iter::repeat_n(SLASH, slashes * 2));
        out.push(QUOTE);
    }

    let mut out = Vec::new();
    quote(&mut out, exe);
    if let Some(config) = config {
        out.extend(" --config ".encode_utf16());
        quote(&mut out, config);
    }
    out
}

#[cfg(any(windows, test))]
fn install_config(args: &[Vec<u16>]) -> io::Result<Option<&[u16]>> {
    let mut args = args.iter().skip(1);
    let mut config = None;
    while let Some(arg) = args.next() {
        if arg.iter().copied().eq("--config".encode_utf16()) {
            config = Some(
                args.next()
                    .filter(|path| !path.is_empty() && !path.starts_with(&[b'-' as u16; 2]))
                    .ok_or_else(|| {
                        io::Error::other("existing loomwm autostart --config needs a path")
                    })?
                    .as_slice(),
            );
        }
    }
    Ok(config)
}

#[cfg(not(windows))]
pub(super) fn run(_: Action, _: Option<&Path>) -> io::Result<&'static str> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "autostart is only supported on Windows",
    ))
}

#[cfg(windows)]
pub(super) use registry::{enable_for_install, run};

#[cfg(windows)]
mod registry {
    use super::{Action, command_line, install_config};
    use std::{io, mem::size_of_val, os::windows::ffi::OsStrExt, path::Path};
    use windows::Win32::{
        Foundation::{
            ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, HLOCAL, LocalFree,
            WIN32_ERROR,
        },
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_ANY,
            RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegGetValueW,
            RegSetValueExW,
        },
        UI::Shell::CommandLineToArgvW,
    };
    use windows::core::{PCWSTR, w};

    const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const NAME: PCWSTR = w!("loomwm");
    const ENABLED: &str = "loomwm autostart enabled";
    const DISABLED: &str = "loomwm autostart disabled";

    fn missing(result: WIN32_ERROR) -> bool {
        matches!(result, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
    }

    fn checked(result: WIN32_ERROR) -> io::Result<()> {
        if result == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(result.0 as i32))
        }
    }

    pub(crate) fn run(action: Action, config: Option<&Path>) -> io::Result<&'static str> {
        match action {
            Action::Enable => {
                let exe = std::env::current_exe()?;
                // Sign-in does not use the caller's working directory.
                let config = config
                    .map(std::path::absolute)
                    .transpose()?
                    .map(|path| path.as_os_str().encode_wide().collect::<Vec<_>>());
                enable(&exe, config.as_deref())?;
                Ok(ENABLED)
            }
            Action::Disable => {
                // SAFETY: both registry names are static NUL-terminated strings.
                let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) };
                if !missing(result) {
                    checked(result)?;
                }
                Ok(DISABLED)
            }
            Action::Status => {
                let mut len = 0;
                // SAFETY: only len is written; passing no data pointer queries the value's existence.
                let result = unsafe {
                    RegGetValueW(
                        HKEY_CURRENT_USER,
                        RUN,
                        NAME,
                        RRF_RT_ANY,
                        None,
                        None,
                        Some(&mut len),
                    )
                };
                if missing(result) {
                    Ok(DISABLED)
                } else {
                    checked(result)?;
                    Ok(ENABLED)
                }
            }
        }
    }

    pub(crate) fn enable_for_install(exe: &Path) -> io::Result<String> {
        let args = registered_args()?;
        let value = enable(exe, install_config(&args)?)?;
        Ok(format!("{ENABLED}: {}", String::from_utf16_lossy(&value)))
    }

    fn registered_args() -> io::Result<Vec<Vec<u16>>> {
        let mut len = 0;
        // SAFETY: names are NUL-terminated; with no data buffer just the size is returned.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                RUN,
                NAME,
                RRF_RT_REG_SZ,
                None,
                None,
                Some(&mut len),
            )
        };
        if missing(result) {
            return Ok(Vec::new());
        }
        checked(result)?;
        let mut value = vec![0u16; (len as usize).div_ceil(2).max(1)];
        len = size_of_val(value.as_slice()) as u32;
        // SAFETY: len is the allocated byte capacity; RegGetValueW terminates a successful REG_SZ read.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                RUN,
                NAME,
                RRF_RT_REG_SZ,
                None,
                Some(value.as_mut_ptr().cast()),
                Some(&mut len),
            )
        };
        if missing(result) {
            return Ok(Vec::new());
        }
        checked(result)?;
        parse_args(&value)
    }

    fn parse_args(value: &[u16]) -> io::Result<Vec<Vec<u16>>> {
        if value.last() != Some(&0) {
            return Err(io::Error::other(
                "existing loomwm autostart value is not NUL-terminated",
            ));
        }
        if value.first() == Some(&0) {
            return Ok(Vec::new());
        }
        let mut count = 0;
        // SAFETY: value is NUL-terminated; the result owns count pointers and their strings.
        let args = unsafe { CommandLineToArgvW(PCWSTR(value.as_ptr()), &mut count) };
        if args.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: all returned pointers are valid until the single allocation is freed.
        unsafe {
            let copied = std::slice::from_raw_parts(args, count as usize)
                .iter()
                .map(|arg| PCWSTR(arg.0).as_wide().to_vec())
                .collect();
            let _ = LocalFree(Some(HLOCAL(args.cast())));
            Ok(copied)
        }
    }

    fn enable(exe: &Path, config: Option<&[u16]>) -> io::Result<Vec<u16>> {
        let exe: Vec<_> = exe.as_os_str().encode_wide().collect();
        let mut value = command_line(&exe, config);
        value.push(0);
        let mut key = HKEY::default();
        // SAFETY: the string literals are NUL-terminated; key receives one owned handle.
        checked(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                RUN,
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut key,
                None,
            )
        })?;
        // SAFETY: the UTF-16 value is NUL-terminated, and the byte slice covers exactly its allocation in use.
        checked(unsafe {
            let bytes =
                std::slice::from_raw_parts(value.as_ptr().cast(), size_of_val(value.as_slice()));
            let result = RegSetValueExW(key, NAME, None, REG_SZ, Some(bytes));
            let _ = RegCloseKey(key);
            result
        })?;
        value.pop();
        Ok(value)
    }

    #[cfg(test)]
    #[test]
    fn windows_decodes_the_previous_registration_without_changing_its_config() {
        let exe: Vec<_> = r"C:\My Downloads\loomwm.exe".encode_utf16().collect();
        let config: Vec<_> = r"D:\My Config\acción\".encode_utf16().collect();
        let mut value = command_line(&exe, Some(&config));
        value.push(0);
        let args = parse_args(&value).unwrap();
        assert_eq!(install_config(&args).unwrap(), Some(config.as_slice()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_keeps_the_registered_config_when_replacing_the_executable() {
        let config = r"D:\My Config\acción.toml";
        let args: Vec<Vec<u16>> = [r"C:\Downloads\loomwm.exe", "--config", config]
            .iter()
            .map(|arg| arg.encode_utf16().collect())
            .collect();
        let executable = r"C:\Program Files\loomwm\loomwm.exe";
        let exe: Vec<_> = executable.encode_utf16().collect();
        assert_eq!(install_config(&[]).unwrap(), None);
        assert_eq!(install_config(&args[..1]).unwrap(), None);
        let value = command_line(&exe, install_config(&args).unwrap());
        assert_eq!(
            String::from_utf16(&value).unwrap(),
            format!("\"{executable}\" --config \"{config}\"")
        );
    }

    #[test]
    fn install_does_not_replace_a_registration_with_a_missing_config_path() {
        let args: Vec<Vec<u16>> = [r"C:\Downloads\loomwm.exe", "--config"]
            .iter()
            .map(|arg| arg.encode_utf16().collect())
            .collect();
        assert_eq!(
            install_config(&args).unwrap_err().to_string(),
            "existing loomwm autostart --config needs a path"
        );
    }

    #[test]
    fn run_value_quotes_the_executable_and_optional_config() {
        let exe = r"C:\Program Files\LoomWM\loomwm.exe";
        let exe_wide: Vec<_> = exe.encode_utf16().collect();
        assert_eq!(
            String::from_utf16(&command_line(&exe_wide, None)).unwrap(),
            format!("\"{exe}\"")
        );
        for (config, quoted) in [
            (r"D:\My Config\acción.toml", r#""D:\My Config\acción.toml""#),
            (r"D:\trailing\", r#""D:\trailing\\""#),
            (r#"D:\\"quote"#, r#""D:\\\\\"quote""#),
        ] {
            let config: Vec<_> = config.encode_utf16().collect();
            assert_eq!(
                String::from_utf16(&command_line(&exe_wide, Some(&config))).unwrap(),
                format!("\"{exe}\" --config {quoted}")
            );
        }
    }
}
