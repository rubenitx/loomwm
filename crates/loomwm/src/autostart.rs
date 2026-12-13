use std::{io, path::Path};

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

#[cfg(not(windows))]
pub(super) fn run(_: Action, _: Option<&Path>) -> io::Result<&'static str> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "autostart is only supported on Windows",
    ))
}

#[cfg(windows)]
pub(super) fn run(action: Action, config: Option<&Path>) -> io::Result<&'static str> {
    run_for(action, config, None)
}

#[cfg(windows)]
pub(super) fn run_for(
    action: Action,
    config: Option<&Path>,
    executable: Option<&Path>,
) -> io::Result<&'static str> {
    use std::{mem::size_of_val, os::windows::ffi::OsStrExt};
    use windows::Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_ANY,
            RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegGetValueW, RegSetValueExW,
        },
    };
    use windows::core::{PCWSTR, w};

    const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const NAME: PCWSTR = w!("loomwm");

    let (result, message) = match action {
        Action::Enable => {
            let current;
            let exe = match executable {
                Some(path) => path,
                None => {
                    current = std::env::current_exe()?;
                    &current
                }
            };
            let exe: Vec<_> = exe.as_os_str().encode_wide().collect();
            // Sign-in does not use the caller's working directory.
            let config = config
                .map(std::path::absolute)
                .transpose()?
                .map(|path| path.as_os_str().encode_wide().collect::<Vec<_>>());
            let mut value = command_line(&exe, config.as_deref());
            value.push(0);
            let mut key = HKEY::default();
            // SAFETY: the string literals are NUL-terminated; key receives one owned handle.
            let result = unsafe {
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
            };
            if result != ERROR_SUCCESS {
                return Err(io::Error::from_raw_os_error(result.0 as i32));
            }
            // SAFETY: the UTF-16 value is NUL-terminated, and the byte slice covers exactly its allocation in use.
            let result = unsafe {
                let bytes = std::slice::from_raw_parts(
                    value.as_ptr().cast(),
                    size_of_val(value.as_slice()),
                );
                let result = RegSetValueExW(key, NAME, None, REG_SZ, Some(bytes));
                let _ = RegCloseKey(key);
                result
            };
            (result, "loomwm autostart enabled")
        }
        Action::Disable => {
            // SAFETY: both registry names are static NUL-terminated strings.
            let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) };
            if matches!(result, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
                return Ok("loomwm autostart disabled");
            }
            (result, "loomwm autostart disabled")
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
            if matches!(result, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
                return Ok("loomwm autostart disabled");
            }
            (result, "loomwm autostart enabled")
        }
    };
    if result == ERROR_SUCCESS {
        Ok(message)
    } else {
        Err(io::Error::from_raw_os_error(result.0 as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
